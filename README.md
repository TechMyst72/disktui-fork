<div align="center">
  <h2>TUI for disk management and partitioning</h2>
</div>

## Demo
There is no video demo at this time 12-13-2026.

## 💡 Prerequisites

### A Linux based system.

### Required packages
- `parted` - partition management
- `sfdisk` - partition resizing (usually included with `util-linux`)
- `e2fsprogs` - ext4 filesystem support
- `cryptsetup` - LUKS encryption support
- `udisks2` - unprivileged mounting, unmounting, ejecting, and power-off
- `eject` - removable media eject (usually included with `util-linux`)

### Optional packages
- `dosfstools` - FAT32 filesystem support
- `ntfs-3g` - NTFS filesystem support
- `exfatprogs` - exFAT filesystem support
- `btrfs-progs` - Btrfs filesystem support
- `xfsprogs` - XFS filesystem support
- `smartmontools` - SMART disk health monitoring

> [!WARNING]
> This tool can perform destructive disk operations. Mounting, unmounting, ejecting, and powering off run through `udisks2` as your normal user and do not require `sudo` or a password. Destructive operations (formatting, partitioning, encryption) will prompt you to authenticate.

## 🚀 Installation

### 📦 crates.io

This fork is unavailable on crates.io as of 12-13-2026.

### ⚒️ Build from source

Run the following commands:

```shell
git clone https://github.com/TechMyst72/disktui-fork
cd disktui-fork
cargo build --release
```

Run with:
```shell
./target/release/disktui-fork
```

Install with:
```shell
cargo install --path .
```

## 🪄 Usage

```bash
disktui-fork            # launch the TUI
disktui-fork --help     # show usage (-h)
disktui-fork --version  # print version (-V)
```

Mounts created by the app are placed in udisks2's default location, typically
`/run/media/$USER/<label>`.

## ⌨️ Keybindings

### Global

`Tab` or `Shift + Tab`: Switch between disks and partitions sections.

`j` or `Down`: Scroll down.

`k` or `Up`: Scroll up.

`?`: Show help.

`R` or `F5`: Refresh the disk list (use after removing or inserting a drive).

`q` or `Esc`: Quit the app.

`Ctrl + c`: Force quit.

### Disks

`i`: Show detailed disk information and SMART data.

`f`: Format entire disk with a filesystem.

`p`: Create a new partition table (GPT/MBR).

`n`: Create a new partition.

`E`: Eject the disk.

`O`: powerOff the disk.

### Partitions

`f`: Format selected partition.

`m`: Mount/unmount selected partition.

`r`: Resize selected partition (must be unmounted, encrypted partitions cannot be resized).

`d`: Delete selected partition.

`e`: Encrypt partition with LUKS2 (destroys all data).

`l`: Lock/unlock encrypted partition (requires passphrase).

## Theming
disktui follows terminal ANSI colors

## 🔐 LUKS Encryption

Press `e` to encrypt a partition with LUKS2, then `l` to lock/unlock it (requires passphrase). Encrypted partitions show 🔒 (locked) or 🔓 (unlocked) and must be unlocked before mounting or formatting.

## ⚖️ License

MIT
