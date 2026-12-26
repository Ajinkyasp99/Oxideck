use anyhow::{Context, Result, bail};
use ksni::TrayMethods;
use oxideck_hub::hub::{Hub, Places};
use oxideck_hub::local::{self, Answer, Request, ask};
use oxideck_hub::protocol::DeviceKind;
use oxideck_hub::tray::{Action, HubTray};
use oxideck_hub::{
    clipboard, config, discovery, hooks, oxishell, phones, server, service, sign, window,
};
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::mpsc;

/// After a break shorter than this, a device that watches again isn't announced again.
const SAME_VISIT: Duration = Duration::from_secs(10 * 60);

const USAGE: &str = "Usage: oxideck-hub [command]

  (no command)  run the hub
  window        open the OxiDeck app
  show phone    show the phone here, with control
  show tablet   show the tablet here, with control
  status        ask the running hub for the laptop's status
  install       add OxiDeck to the app menu, and start the hub now and at every login
  uninstall     undo that
  hooks install    show Claude Code and Codex tasks on the phone and tablet
  hooks uninstall  undo that
  --version     show the version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => run(),
        ["window"] => return ExitCode::from(window::run("devices").get()),
        ["window", page @ ("devices" | "agents" | "shelf" | "pair")] => {
            return ExitCode::from(window::run(page).get());
        }
        // Started by the hub itself while a device is watching.
        ["sign"] => return ExitCode::from(sign::run().get()),
        ["show", "phone"] => return exit_code(phones::run(DeviceKind::Phone)),
        ["show", "tablet"] => return exit_code(phones::run(DeviceKind::Tablet)),
        ["status"] => print_status(),
        ["install"] => {
            service::install().map(|()| println!("The hub is running and will start at login."))
        }
        // The hooks would only give errors without the program they run.
        ["uninstall"] => hooks_command(false)
            .and_then(|()| service::uninstall())
            .map(|()| println!("The hub is stopped and will no longer start at login.")),
        ["hooks", "install"] => hooks_command(true),
        ["hooks", "uninstall"] => hooks_command(false),
        ["--version"] => {
            println!("oxideck-hub {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(anyhow::anyhow!("unknown command\n\n{USAGE}")),
    };
    exit_code(result.map(|()| ExitCode::SUCCESS))
}

fn exit_code(result: Result<ExitCode>) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run() -> Result<()> {
    let hub = Hub::open(Places {
        settings: config::default_path()?,
        home: config::home()?,
        display: std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into()),
        shelf: config::default_shelf()?,
        oxishell: oxishell::socket_path(),
        input_system: config::config_home()?.join("ibus/bus"),
    })?;
    let port = hub.port();
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .with_context(|| format!("port {port} is not free; is the hub already running?"))?;
    let commands = local::listen(&local::socket_path()?)?;
    println!("OxiDeck hub is listening on port {port}");
    clipboard::watch(hub.clone());

    let (actions, mut picked) = mpsc::unbounded_channel();
    let tray = HubTray {
        connected: 0,
        watched: false,
        has_phone: hub.devices().iter().any(|d| d.kind == DeviceKind::Phone),
        has_tablet: hub.devices().iter().any(|d| d.kind == DeviceKind::Tablet),
        actions,
    };
    // At login the hub can start before the top bar, so don't treat a missing tray as a failure.
    let tray = match tray.assume_sni_available(true).spawn().await {
        Ok(tray) => Some(tray),
        Err(error) => {
            eprintln!("running without a tray icon: {error}");
            None
        }
    };

    let (mut connected, mut viewers) = (hub.connected(), hub.viewers());
    let show_state = async {
        let mut watched = false;
        let mut last_watched: Option<Instant> = None;
        loop {
            tokio::select! {
                Ok(()) = connected.changed() => {}
                Ok(()) = viewers.changed() => {}
            }
            let devices = connected.borrow_and_update().len();
            let was_watched =
                std::mem::replace(&mut watched, !viewers.borrow_and_update().is_empty());
            if watched && !was_watched {
                // A phone that only slept for a moment isn't news.
                if last_watched.is_none_or(|ended| ended.elapsed() > SAME_VISIT) {
                    start_part(&["sign"]); // closes itself
                }
            } else if was_watched && !watched {
                last_watched = Some(Instant::now());
            }
            if let Some(tray) = &tray {
                let paired = hub.devices();
                let has = |kind| paired.iter().any(|device| device.kind == kind);
                tray.update(|tray| {
                    tray.has_phone = has(DeviceKind::Phone);
                    tray.has_tablet = has(DeviceKind::Tablet);
                    tray.connected = devices;
                    tray.watched = watched;
                })
                .await;
            }
        }
    };
    let follow_menu = async {
        while let Some(action) = picked.recv().await {
            match action {
                Action::OpenWindow(page) => start_part(&["window", page]),
                Action::Show(DeviceKind::Phone) => start_part(&["show", "phone"]),
                Action::Show(DeviceKind::Tablet) => start_part(&["show", "tablet"]),
                Action::DisconnectViewers => hub.disconnect_viewers(),
                Action::Quit => return,
            }
        }
        // Without a tray there is no menu to follow.
        std::future::pending::<()>().await;
    };

    tokio::select! {
        result = server::serve(listener, hub.clone()) => result,
        () = local::serve(commands, hub.clone()) => Ok(()),
        () = discovery::announce(&hub.id, port) => Ok(()),
        () = show_state => Ok(()),
        () = follow_menu => Ok(()),
    }
}

/// Starts one of the hub's own windows as a separate program.
fn start_part(args: &[&str]) {
    match std::env::current_exe() {
        Ok(program) => start(Command::new(program).args(args)),
        Err(error) => eprintln!("could not open the {}: {error}", args[0]),
    }
}

fn start(command: &mut Command) {
    match command.spawn() {
        // Waiting for it keeps a finished program from staying behind as a zombie.
        Ok(mut part) => drop(tokio::spawn(async move { part.wait().await })),
        Err(error) => eprintln!("could not start {command:?}: {error}"),
    }
}

fn hooks_command(install: bool) -> Result<()> {
    let changed = if install {
        hooks::install(&service::deck_path()?)?
    } else {
        hooks::uninstall()?
    };
    for path in &changed {
        println!("Changed {}", path.display());
    }
    if changed.is_empty() {
        println!("Nothing to change.");
    } else if install {
        println!("In Codex, type /hooks once and trust the new hooks.");
    }
    Ok(())
}

fn print_status() -> Result<()> {
    let Answer::Status(status) = ask(&Request::Status)? else {
        bail!("unexpected answer from the hub");
    };
    println!("Laptop:  {}", status.name);
    println!("Hub:     {}", status.hub_version);
    if let Some(battery) = status.battery {
        let state = if battery.charging { ", charging" } else { "" };
        println!("Battery: {}%{state}", battery.percent);
    }
    Ok(())
}
