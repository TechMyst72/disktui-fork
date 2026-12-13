use std::io;
use std::sync::Arc;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use disktui_fork::app::{App, AppResult};
use disktui_fork::config::Config;
use disktui_fork::event::{Event, EventHandler};
use disktui_fork::handler::handle_key_events;
use disktui_fork::tui::Tui;

fn print_help() {
	println!(
		"disktui-fork {}\n\
		TUI for disk management and partitioning\n\
		\n\
		Usage:\n\
		\x20 disktui-fork [OPTIONS]\n\
		\n\
		Options:\n\
		\x20 -h, --help     Print help\n\
		\x20 -V, --version  Print version",
		env!("CARGO_PKG_VERSION")
	);
}

fn handle_args() {
	for arg in std::env::args().skip(1) {
		match arg.as_str() {
			"--version" | "-V" => {
				println!("disktui-fork {}", env!("CARGO_PKG_VERSION"));
				std::process::exit(0);
			}
			"--help" | "-h" => {
				print_help();
				std::process::exit(0);
			}
			other => {
				eprintln!("error: unexpected argument '{}'", other);
				eprintln!("\nRun 'disktui-fork --help' for usage.");
				std::process::exit(2);
			}
		}
	}
}

#[tokio::main]
async fn main() -> AppResult<()> {
	handle_args();

	let config = Arc::new(Config::new());

	let backend = CrosstermBackend::new(io::stdout());
	let terminal = Terminal::new(backend)?;
	let events = EventHandler::new(100);
	let mut tui = Tui::new(terminal, events);
	tui.init()?;

	let mut app = App::new(None).await?;

    while app.running {
        tui.draw(&mut app)?;

        match tui.events.next().await? {
            Event::Tick => {
                app.tick().await?;
            }
            Event::Key(key_event) => {
                handle_key_events(key_event, &mut app, tui.events.sender.clone(), config.clone()).await?;
            }
            Event::Notification(notification) => {
                app.notifications.push(notification);
            }
            Event::Refresh => {
                app.refresh().await?;
            }
            Event::StartProgress(message) => {
                app.progress.show_dialog = true;
                app.progress.message = message;
                app.progress.spinner_index = 0;
            }
            Event::EndProgress => {
                app.progress.show_dialog = false;
                app.progress.message.clear();
                app.progress.disk_name.clear();
                app.progress.disk_model.clear();
                app.operation_in_progress.store(false, std::sync::atomic::Ordering::Release);
            }
        }
    }

    tui.exit()?;
    Ok(())
}
