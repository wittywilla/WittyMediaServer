// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `config init`: a starter config file.

use std::path::PathBuf;

use crate::{Environment, Error, FILE_NAME, user_config_file};

/// The text of a starter file. Every key is there, switched off with a `#`, so that the file says what can be set.
/// A portable one names the folder `data` beside it.
pub fn starter(portable: bool) -> String {
    if portable {
        return "# Everything this server keeps is beside the program: this file, and the folder data.\n\
                portable = true\ndata-dir = \"data\"\n"
            .into();
    }
    "# WittyMediaServer's config file. Remove the # before a setting to use it. A flag or an environment\n\
     # variable (WITTY_ and the name in capitals, such as WITTY_LISTEN) outranks this file.\n\
     # A folder that isn't a full path is taken from this file's folder.\n\n\
     # portable = false\n\
     # listen = \"[::]:9797\"\n\
     # data-dir = \"\"\n\
     # cache-dir = \"\"\n\
     # metadata-dir = \"\"\n\
     # transcode-dir = \"\"\n\
     # log-dir = \"\"\n\
     # log-level = \"info\"\n\
     # ffmpeg = \"\"\n\
     # ffprobe = \"\"\n\
     # max-transcodes = 4\n\
     # max-connections = 2048\n\
     # p2p-port = 0\n\
     # memory-limit = \"\"\n\
     # public-url = \"\"\n\
     # remote-access = false\n\
     # setup-from-home = false\n\
     # allow-network-paths = false\n\
     # gaming-custom-cores = false\n\
     # only-official-modules = false\n\
     # local-module-store = \"\"\n\
     # local-module-store-key = \"\"\n\
     # stem-separator = \"\"\n\
     # trusted-proxies = \"\"\n\
     # import-folders = \"\"\n\
     # open-browser = true\n"
        .into()
}

/// Writes a starter config file, in the user's config folder or, `portable`, beside the program. Refuses to replace
/// one. Returns where it went.
pub fn init(env: &Environment, portable: bool) -> Result<PathBuf, Error> {
    let target =
        if portable { env.program_dir.join(FILE_NAME) } else { user_config_file(env).ok_or(Error::NoDataDir)? };
    let read = |source| Error::Read { path: target.clone(), source };
    if target.exists() {
        return Err(Error::Exists(target));
    }
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(read)?;
    }
    std::fs::write(&target, starter(portable)).map_err(read)?;
    Ok(target.clone())
}
