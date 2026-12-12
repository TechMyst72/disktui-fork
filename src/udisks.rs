use crate::event::Event;
use crate::notification::{Notification, NotificationLevel};
use crate::operations::{get_device_mount_point, get_device_path, is_mounted, validate_device_name};
use anyhow::{anyhow, Context, Result};
use std::process::Output;
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

fn notify(sender: &UnboundedSender<Event>, level: NotificationLevel, message: impl Into<String>) {
	let _ = Notification::send(message.into(), level, sender);
}

fn progress_start(sender: &UnboundedSender<Event>, message: impl Into<String>) {
	let _ = sender.send(Event::StartProgress(message.into()));
}

fn progress_end(sender: &UnboundedSender<Event>) {
	let _ = sender.send(Event::EndProgress);
}

fn command_error(tool: &str, package: &str, error: std::io::Error) -> anyhow::Error {
	if error.kind() == std::io::ErrorKind::NotFound {
		anyhow!("{} not found. Install the {} package.", tool, package)
	} else {
		anyhow!("Failed to execute {}: {}", tool, error)
	}
}

async fn run_udisksctl(args: &[&str]) -> Result<Output> {
	Command::new("udisksctl")
		.args(args)
		.output()
		.await
		.map_err(|e| command_error("udisksctl", "udisks2", e))
}

async fn run_eject(device_path: &str) -> Result<Output> {
	Command::new("eject")
		.arg(device_path)
		.output()
		.await
		.map_err(|e| command_error("eject", "eject (util-linux)", e))
}

fn json_flag(value: &serde_json::Value) -> bool {
	match value {
		serde_json::Value::Bool(b) => *b,
		serde_json::Value::Number(n) => n.as_u64().unwrap_or(0) != 0,
		serde_json::Value::String(s) => matches!(s.trim(), "1" | "true"),
		_ => false,
	}
}

struct DiskNode {
	name: String,
	kind: String,
	mountpoints: Vec<String>,
}

fn collect_disk_nodes(value: &serde_json::Value, out: &mut Vec<DiskNode>) {
	let name = value["name"].as_str().unwrap_or("").to_string();
	let kind = value["type"].as_str().unwrap_or("").to_string();

	let mut mountpoints: Vec<String> = value["mountpoints"]
		.as_array()
		.map(|arr| {
			arr.iter()
				.filter_map(|m| m.as_str().map(String::from))
				.collect()
		})
		.unwrap_or_default();
	if mountpoints.is_empty()
		&& let Some(mp) = value["mountpoint"].as_str()
	{
		mountpoints.push(mp.to_string());
	}

	out.push(DiskNode {
		name,
		kind,
		mountpoints,
	});

	if let Some(children) = value["children"].as_array() {
		for child in children {
			collect_disk_nodes(child, out);
		}
	}
}

async fn list_disk_nodes(disk: &str) -> Result<Vec<DiskNode>> {
	let device_path = format!("/dev/{}", disk);

	let mut output = Command::new("lsblk")
		.args(["-J", "-o", "NAME,TYPE,MOUNTPOINTS", &device_path])
		.output()
		.await
		.context("Failed to execute lsblk")?;

	if !output.status.success() {
		output = Command::new("lsblk")
			.args(["-J", "-o", "NAME,TYPE,MOUNTPOINT", &device_path])
			.output()
			.await
			.context("Failed to execute lsblk")?;
	}

	if !output.status.success() {
		return Err(anyhow!("Device {} does not exist", device_path));
	}

	let json: serde_json::Value =
		serde_json::from_slice(&output.stdout).context("Failed to parse lsblk output")?;

	let mut nodes = Vec::new();
	if let Some(devices) = json["blockdevices"].as_array() {
		for dev in devices {
			collect_disk_nodes(dev, &mut nodes);
		}
	}
	Ok(nodes)
}

async fn query_disk_traits(disk: &str) -> Result<(bool, bool)> {
	let output = Command::new("lsblk")
		.args(["-J", "-d", "-o", "NAME,TYPE,RM,TRAN", &format!("/dev/{}", disk)])
		.output()
		.await
		.context("Failed to execute lsblk")?;

	if !output.status.success() {
		return Err(anyhow!("Device /dev/{} does not exist", disk));
	}

	let json: serde_json::Value =
		serde_json::from_slice(&output.stdout).context("Failed to parse lsblk output")?;
	let dev = json["blockdevices"]
		.get(0)
		.ok_or_else(|| anyhow!("Device /dev/{} not found", disk))?;

	if dev["type"].as_str() != Some("disk") {
		return Err(anyhow!("{} is not a whole disk", disk));
	}

	Ok((json_flag(&dev["rm"]), dev["tran"].as_str() == Some("usb")))
}

pub async fn mount_device(device: &str, sender: &UnboundedSender<Event>) -> Result<()> {
	validate_device_name(device)?;

	let device_path = get_device_path(device);
	if !std::path::Path::new(&device_path).exists() {
		let message = format!(
			"Device {} does not exist. If this is a LUKS device, ensure it is unlocked first.",
			device_path
		);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	if is_mounted(device).await? {
		notify(
			sender,
			NotificationLevel::Warning,
			format!("{} already mounted", device),
		);
		return Ok(());
	}

	progress_start(sender, format!("Mounting {}...", device));
	let output = run_udisksctl(&[
		"mount",
		"--no-user-interaction",
		"-b",
		device_path.as_str(),
	])
	.await;
	progress_end(sender);
	let output = output?;

	if !output.status.success() {
		let err = String::from_utf8_lossy(&output.stderr);
		let message = format!("Mount failed: {}", err.trim());
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	match get_device_mount_point(&device_path).await {
		Some(mount_point) => notify(
			sender,
			NotificationLevel::Info,
			format!("Mounted {} at {}", device, mount_point),
		),
		None => notify(
			sender,
			NotificationLevel::Info,
			format!("Mounted {}", device),
		),
	}

	Ok(())
}

pub async fn unmount_device(device: &str, sender: &UnboundedSender<Event>) -> Result<()> {
	validate_device_name(device)?;

	let device_path = get_device_path(device);
	if !std::path::Path::new(&device_path).exists() {
		let message = format!("Device {} does not exist", device_path);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	if !is_mounted(device).await? {
		notify(
			sender,
			NotificationLevel::Warning,
			format!("{} not mounted", device),
		);
		return Ok(());
	}

	progress_start(sender, format!("Unmounting {}...", device));
	let mut output = run_udisksctl(&[
		"unmount",
		"--no-user-interaction",
		"-b",
		device_path.as_str(),
	])
	.await;

	if let Ok(ref result) = output
		&& !result.status.success()
	{
		let err = String::from_utf8_lossy(&result.stderr);
		if err.contains("busy") {
			notify(
				sender,
				NotificationLevel::Warning,
				format!(
					"Device {} is busy. Attempting lazy unmount...",
					device
				),
			);
			output = run_udisksctl(&[
				"unmount",
				"--no-user-interaction",
				"--force",
				"-b",
				device_path.as_str(),
			])
			.await;
			if let Ok(ref forced) = output
				&& forced.status.success()
			{
				progress_end(sender);
				notify(
					sender,
					NotificationLevel::Warning,
					format!(
						"Lazy unmount initiated for {}. Device still in use - wait before formatting/deleting!",
						device
					),
				);
				return Ok(());
			}
		}
	}
	progress_end(sender);
	let output = output?;

	if !output.status.success() {
		let err = String::from_utf8_lossy(&output.stderr);
		let message = format!("Unmount failed: {}", err.trim());
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	notify(
		sender,
		NotificationLevel::Info,
		format!("Unmounted {}", device),
	);

	Ok(())
}

/// Unmounts everything on the disk and closes any open LUKS mappings so the drive
/// can be removed. Unlike the normal unmount path this is strict: no lazy unmount
/// fallback, because powering off a drive that is still in use would lose data.
async fn release_disk(disk: &str, sender: &UnboundedSender<Event>) -> Result<()> {
	let nodes = list_disk_nodes(disk).await?;

	// Preflight: refuse before touching anything.
	const PROTECTED: [&str; 6] = ["/", "/boot", "/boot/efi", "/usr", "/var", "[SWAP]"];
	for node in &nodes {
		if node.kind == "lvm" || node.kind.starts_with("raid") {
			return Err(anyhow!(
				"Active {} device {} on {}. Deactivate it first.",
				node.kind,
				node.name,
				disk
			));
		}
		for mp in &node.mountpoints {
			if PROTECTED.contains(&mp.as_str()) {
				return Err(anyhow!(
					"{} is in use by the system ({}). Refusing to continue.",
					node.name,
					mp
				));
			}
		}
	}

	// Children come after their parents in lsblk output, so walk in reverse to
	// release nested devices (e.g. a filesystem on an unlocked LUKS mapping)
	// before the devices underneath them.
	let mounted_nodes: Vec<&DiskNode> = nodes
		.iter()
		.rev()
		.filter(|n| !n.mountpoints.is_empty())
		.collect();
	let crypt_nodes: Vec<&DiskNode> = nodes
		.iter()
		.rev()
		.filter(|n| n.kind == "crypt")
		.collect();

	for node in mounted_nodes.iter().chain(crypt_nodes.iter()) {
		validate_device_name(&node.name)?;
	}

	if mounted_nodes.is_empty() && crypt_nodes.is_empty() {
		return Ok(());
	}

	progress_start(sender, format!("Unmounting partitions on {}...", disk));
	let _ = Command::new("sync").output().await;

	let mut failure: Option<anyhow::Error> = None;

	for node in &mounted_nodes {
		let path = get_device_path(&node.name);
		let output = match run_udisksctl(&[
			"unmount",
			"--no-user-interaction",
			"-b",
			path.as_str(),
		])
		.await
		{
			Ok(output) => output,
			Err(error) => {
				failure = Some(error);
				break;
			}
		};

		if !output.status.success() {
			let err = String::from_utf8_lossy(&output.stderr);
			failure = Some(anyhow!(
				"Could not unmount {}: {}. Close anything using it and try again.",
				node.name,
				err.trim()
			));
			break;
		}

		notify(
			sender,
			NotificationLevel::Info,
			format!("Unmounted {}", node.name),
		);
	}

	if failure.is_none() {
		for node in &crypt_nodes {
			let path = get_device_path(&node.name);
			let output = match run_udisksctl(&[
				"lock",
				"--no-user-interaction",
				"-b",
				path.as_str(),
			])
			.await
			{
				Ok(output) => output,
				Err(error) => {
					failure = Some(error);
					break;
				}
			};

			if !output.status.success() {
				let err = String::from_utf8_lossy(&output.stderr);
				failure = Some(anyhow!("Could not lock {}: {}", node.name, err.trim()));
				break;
			}

			notify(
				sender,
				NotificationLevel::Info,
				format!("Locked {}", node.name),
			);
		}
	}

	let _ = Command::new("sync").output().await;
	progress_end(sender);

	match failure {
		Some(error) => Err(error),
		None => Ok(()),
	}
}

pub async fn eject_disk(disk: &str, sender: &UnboundedSender<Event>) -> Result<()> {
	validate_device_name(disk)?;

	let (removable, _usb) = query_disk_traits(disk).await?;
	if !removable {
		let message = format!(
			"{} is not a removable drive. For USB hard drives/SSDs use power off instead.",
			disk
		);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	release_disk(disk, sender).await?;

	let device_path = format!("/dev/{}", disk);
	progress_start(sender, format!("Ejecting {}...", disk));
	let output = run_eject(&device_path).await;
	progress_end(sender);
	let output = output?;

	if !output.status.success() {
		let err = String::from_utf8_lossy(&output.stderr);
		let message = format!(
			"Eject failed: {}. Partitions were unmounted; try power off instead.",
			err.trim()
		);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	notify(
		sender,
		NotificationLevel::Info,
		format!("Ejected {}", disk),
	);
	Ok(())
}

pub async fn power_off_disk(disk: &str, sender: &UnboundedSender<Event>) -> Result<()> {
	validate_device_name(disk)?;

	let (_removable, usb) = query_disk_traits(disk).await?;
	if !usb {
		let message = format!(
			"{} is not a USB drive. Power off is only available for USB devices.",
			disk
		);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	release_disk(disk, sender).await?;

	let device_path = format!("/dev/{}", disk);
	progress_start(sender, format!("Powering off {}...", disk));
	let output = run_udisksctl(&[
		"power-off",
		"--no-user-interaction",
		"-b",
		device_path.as_str(),
	])
	.await;
	progress_end(sender);
	let output = output?;

	if !output.status.success() {
		let err = String::from_utf8_lossy(&output.stderr);
		let message = format!(
			"Power off failed: {}. Partitions were unmounted.",
			err.trim()
		);
		notify(sender, NotificationLevel::Error, message.clone());
		return Err(anyhow!(message));
	}

	notify(
		sender,
		NotificationLevel::Info,
		format!("Powered off {}. It is now safe to unplug.", disk),
	);
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn collects_nested_mounts_and_crypt_devices() {
		let json: serde_json::Value = serde_json::from_str(
			r#"{"blockdevices":[{"name":"sdb","type":"disk","mountpoints":[null],
			"children":[
				{"name":"sdb1","type":"part","mountpoints":["/run/media/u/USB","/mnt/sdb1"]},
				{"name":"sdb2","type":"part","mountpoints":[null],
				 "children":[{"name":"luks-abc","type":"crypt","mountpoints":["/mnt/luks-abc"]}]}
			]}]}"#,
		)
		.unwrap();

		let mut nodes = Vec::new();
		collect_disk_nodes(&json["blockdevices"][0], &mut nodes);

		let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
		assert_eq!(names, ["sdb", "sdb1", "sdb2", "luks-abc"]);
		assert!(nodes[0].mountpoints.is_empty());
		assert_eq!(nodes[1].mountpoints.len(), 2);
		assert_eq!(nodes[3].kind, "crypt");
	}

	#[test]
	fn falls_back_to_legacy_single_mountpoint() {
		let json: serde_json::Value =
			serde_json::from_str(r#"{"name":"sdc1","type":"part","mountpoint":"/mnt/sdc1"}"#)
				.unwrap();
		let mut nodes = Vec::new();
		collect_disk_nodes(&json, &mut nodes);
		assert_eq!(nodes[0].mountpoints, ["/mnt/sdc1"]);
	}
}
