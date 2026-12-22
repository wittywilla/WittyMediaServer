// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `config`: what the server starts with.

use std::path::Path;

use wms_config::{Config, DataFrom, Environment, SetBy};

use super::Error;

/// The `config` commands.
#[derive(Debug, clap::Subcommand)]
pub enum ConfigCommand {
    /// Show the config file, the folders and the port, and what set each.
    Path,
    /// Write a starter config file, in the user's config folder, or beside the program with --portable.
    Init {
        /// Everything beside the program: the server can live on a USB stick or in one folder.
        #[arg(long)]
        portable: bool,
    },
    /// Show the port, or choose one for the next start: it goes in the config file.
    Port {
        /// From 1 to 65535.
        port: Option<u16>,
        /// Save it in config.toml in the data folder named by --data, whatever this account's own config says: for
        /// installers.
        #[arg(long, requires = "port")]
        in_data: bool,
    },
}

/// `config init`.
pub fn init(portable: bool) -> Result<(), Error> {
    let file = wms_config::init(&Environment::current(), portable)?;
    println!("Wrote {}", file.display());
    Ok(())
}

/// `config port --in-data`: done without reading the config, so the account an installer runs as changes nothing.
pub fn port_in_data(data_dir: Option<&Path>, port: u16) -> Result<(), Error> {
    let data_dir = data_dir.filter(|d| !d.as_os_str().is_empty()).ok_or(Error::InDataNeedsData)?;
    let file = wms_config::save_port_in_data(data_dir, port)?;
    println!("Saved in {}. The server answers on port {port} from its next start.", file.display());
    Ok(())
}

impl ConfigCommand {
    /// `path` and `port`. `init` is done before the config is read.
    pub fn run(self, config: &Config) -> Result<(), Error> {
        let set_by = match config.set_by {
            SetBy::Default => "nothing sets it, so it's the usual one".to_owned(),
            SetBy::File => format!("set in {}", config.file.display()),
            SetBy::Command => "set by --listen or WITTY_LISTEN".to_owned(),
        };
        match self {
            ConfigCommand::Init { .. } => {}
            ConfigCommand::Path => {
                let file = if config.file_exists { "" } else { " (not there: everything is as usual)" };
                println!("Config file: {}{file}", config.file.display());
                println!("Portable:    {}", if config.portable { "yes" } else { "no" });
                println!("Data folder: {} ({})", config.data_dir.display(), from(config.data_from));
                println!("Cache:       {}", config.cache_dir.display());
                println!("Artwork:     {}", config.metadata_dir.display());
                println!("Transcodes:  {}", config.transcode_dir.display());
                println!("Logs:        {}", config.log_dir.display());
                println!("Port:        {} ({set_by})", config.listen.port());
            }
            ConfigCommand::Port { port: None, .. } => println!("{} ({set_by})", config.listen.port()),
            ConfigCommand::Port { port: Some(port), .. } => {
                if config.set_by == SetBy::Command {
                    return Err(Error::PortSetElsewhere);
                }
                // The port it's on now may be busy with this very server.
                if port != config.listen.port() {
                    wms_config::check_port(config.listen, port)?;
                }
                wms_config::save_port(&config.file, config.listen, port)?;
                println!("Saved in {}. The server answers on port {port} from its next start.", config.file.display());
            }
        }
        Ok(())
    }
}

/// Words for where the data folder came from.
fn from(from: DataFrom) -> &'static str {
    match from {
        DataFrom::Flag => "from --data",
        DataFrom::Env => "from WITTY_DATA_DIR",
        DataFrom::Config => "from the config file",
        DataFrom::Portable => "portable, beside the program",
        DataFrom::Pointer => "where setup or Settings put it",
        DataFrom::Install => "in the install folder",
        DataFrom::Container => "a container's /config",
        DataFrom::Service => "the service's folder",
        DataFrom::Default => "the usual place",
    }
}
