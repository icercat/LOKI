//! Looking at a host that runs in another process, and asking it for things.

use std::{path::Path, time::Duration};

use loki_server::{
    Action, HostConfig, Presence, address_for_devices, ask, is_outdated, network_address,
    open_configured_store, presence,
};
use toml::Table;

use crate::{Outcome, forms::text, parts};

/// A host has to say goodbye to its devices and helpers first.
const AT_MOST: Duration = Duration::from_secs(60);
const NOT_RUNNING: &str = "Loki is not running with this data folder";
const IN_THE_APP: &str = "the Loki app uses this data folder; close or reopen it instead";

pub fn restart(data_dir: &Path) -> Outcome {
    request(data_dir, Action::Restart)?;
    println!("Restarted.");
    Ok(())
}

pub fn stop(data_dir: &Path) -> Outcome {
    request(data_dir, Action::Stop)?;
    println!("Stopped.");
    Ok(())
}

/// Returns once it is done, or with the reason why it is not.
pub fn request(data_dir: &Path, action: Action) -> Outcome {
    match presence(data_dir) {
        Presence::Nobody { .. } => return Err(NOT_RUNNING.into()),
        Presence::App => return Err(IN_THE_APP.into()),
        Presence::Server(_) => {}
    }
    let done = ask(data_dir, action)?.wait(data_dir, AT_MOST);
    done.map_err(|problem| match presence(data_dir) {
        Presence::Server(state) if state.address.is_some() => {
            format!("{problem}. It goes on with the settings from before")
        }
        _ => problem,
    })?;
    Ok(())
}

/// The end of every message about a change.
pub fn when_it_counts(data_dir: &Path) -> &'static str {
    match presence(data_dir) {
        Presence::Server(_) => "Counts after: loki-server restart",
        _ => "Counts from the next start.",
    }
}

pub async fn status(data_dir: &Path) -> Outcome {
    for (name, value) in running(&presence(data_dir)) {
        println!("{name}: {value}");
    }
    if matches!(presence(data_dir), Presence::Server(_)) && is_outdated(data_dir) {
        println!(
            "settings: changed since the start. {}",
            when_it_counts(data_dir)
        );
    }
    println!("data: {}", data_dir.display());
    if !HostConfig::path(data_dir).exists() {
        println!("Not set up yet. Start with: loki-server setup");
        return Ok(());
    }
    let config = HostConfig::load(data_dir)?;
    let missing = parts::missing(data_dir)?;
    for (name, value) in switched_on(&config, &missing) {
        println!("{name}: {value}");
    }
    let devices = match open_configured_store(data_dir).await {
        Ok(store) => store.devices().await.map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    match devices {
        Ok(devices) => println!("devices: {}", devices.len()),
        Err(error) => println!("devices: unknown, {error}"),
    }
    Ok(())
}

type Line = (&'static str, String);

fn running(presence: &Presence) -> Vec<Line> {
    let state = match presence {
        Presence::App => return vec![("running", "yes, in the Loki app".into())],
        Presence::Nobody { problem } => {
            let problem = problem.clone().map(|problem| ("problem", problem));
            return std::iter::once(("running", "no".into()))
                .chain(problem)
                .collect();
        }
        Presence::Server(state) => state,
    };
    let address = state
        .address
        .map(|address| ("address", address.to_string()));
    let others = state
        .address
        .filter(|address| !address.ip().is_loopback())
        .map(|address| address_for_devices(address, network_address()).to_string());
    let problem = state.problem.clone().map(|problem| ("problem", problem));
    let running = match state.address {
        Some(_) => "yes",
        None => "starting",
    };
    std::iter::once(("running", running.into()))
        .chain(address)
        .chain(others.map(|address| ("other devices", address)))
        .chain(problem)
        .collect()
}

/// What is set up, not whether every service answers.
fn switched_on(config: &HostConfig, missing: &[parts::Part]) -> Vec<Line> {
    let kind = |table: &Table, default: &str| match text(table, "kind") {
        "" => default.to_owned(),
        kind => kind.to_owned(),
    };
    let helped = |part: parts::Part, default: &str| {
        let kind = kind(part.table(config), default);
        match missing.contains(&part) {
            true => format!("{kind}, not downloaded"),
            false => kind,
        }
    };
    let model = match text(&config.model, "model") {
        "" => kind(&config.model, "none"),
        model => format!("{model} ({})", kind(&config.model, "none")),
    };
    let folders = match (&config.tools, config.tools.folders.len()) {
        (tools, 0) if tools.enabled => "no folders".to_owned(),
        (tools, count) if tools.enabled && tools.write => format!("{count}, may be changed"),
        (tools, count) if tools.enabled => format!("{count}, read only"),
        _ => "off".to_owned(),
    };
    let search = match config.tools.enabled && config.tools.web {
        true => kind(&config.search, "exa"),
        false => "off".to_owned(),
    };
    let switch = |is_on: bool| if is_on { "on" } else { "off" }.to_owned();
    vec![
        ("model", model),
        ("memory", helped(parts::Part::Memory, "lexical")),
        ("voice", helped(parts::Part::Voice, "off")),
        ("hearing", helped(parts::Part::Hearing, "off")),
        ("search", search),
        ("folders", folders),
        ("commands", switch(config.commands.enabled)),
        ("dream", switch(config.dream.enabled)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_says_what_is_on() {
        let folder = tempfile::tempdir().unwrap();
        let mut config = HostConfig::look(folder.path()).unwrap();
        config.voice = toml::from_str("kind = \"built_in\"").unwrap();
        config.tools.folders = vec!["/notes".into()];
        let lines = switched_on(&config, &[parts::Part::Voice]);
        let of = |name: &str| {
            let line = lines.iter().find(|(known, _)| *known == name);
            line.map(|(_, value)| value.as_str()).unwrap()
        };
        assert_eq!(of("model"), "scripted");
        assert_eq!(of("voice"), "built_in, not downloaded");
        assert_eq!(of("search"), "exa");
        assert_eq!(of("folders"), "1, read only");
        assert_eq!(of("commands"), "off");
    }

    #[test]
    fn a_failed_start_is_told() {
        let problem = Some("no port".to_owned());
        let lines = running(&Presence::Nobody { problem });
        assert_eq!(lines[1], ("problem", "no port".to_owned()));
        assert_eq!(running(&Presence::App).len(), 1);
    }
}
