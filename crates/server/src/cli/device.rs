//! The devices that may connect.

use std::path::Path;

use loki_server::{
    HostConfig, Presence, address_for_devices, network_address, open_configured_store, presence,
};

use crate::Outcome;

#[derive(clap::Subcommand)]
pub enum DeviceCommand {
    /// Add a device and print its token once.
    Add {
        name: String,
    },
    List,
    /// Disconnects within 15 seconds.
    Revoke {
        id: String,
    },
}

/// Where devices find this host, as they have it typed in.
pub struct Reach {
    pub address: String,
    /// Whether anything but this computer can get there.
    pub is_open: bool,
}

/// What a running host says counts, then the config file.
pub fn reach(data_dir: &Path) -> Result<Reach, Box<dyn std::error::Error>> {
    let running = match presence(data_dir) {
        Presence::Server(state) => state.address,
        _ => None,
    };
    let listen = match running {
        Some(address) => address,
        None => HostConfig::look(data_dir)?.server.listen,
    };
    Ok(Reach {
        address: address_for_devices(listen, network_address()).to_string(),
        is_open: !listen.ip().is_loopback(),
    })
}

/// Returns the token, which nobody can ask for again.
pub async fn add(data_dir: &Path, name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let store = open_configured_store(data_dir).await?;
    let (_, token) = store.add_device(name.trim()).await?;
    Ok(token)
}

pub async fn manage(data_dir: &Path, command: DeviceCommand) -> Outcome {
    match command {
        DeviceCommand::Add { name } => {
            let token = add(data_dir, &name).await?;
            println!("{}\n{token}\nThis token is shown only once.", name.trim());
            let reach = reach(data_dir)?;
            println!("In the app, connect to {}.", reach.address);
            if !reach.is_open {
                println!("Only this computer can connect; loki-server setup lets others in.");
            }
        }
        DeviceCommand::List => {
            let store = open_configured_store(data_dir).await?;
            for device in store.devices().await? {
                println!("{}  {}", device.id, device.name);
            }
        }
        DeviceCommand::Revoke { id } => {
            open_configured_store(data_dir)
                .await?
                .revoke_device(&id)
                .await?;
        }
    }
    Ok(())
}
