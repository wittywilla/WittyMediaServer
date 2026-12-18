// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API, as modules call it. What isn't answered here yet answers that it isn't (RUST-SERVER.md, RS5).

use crate::Inner;
use std::sync::{PoisonError, Weak};
use witty_api::{
    Problem,
    host::{Grant, Grants, HostApi, HostInfo, Token},
};
use witty_hostkit::token::{self, Claims};

/// The Host API. It holds the modules only weakly, so they can go.
pub(crate) struct Api(pub(crate) Weak<Inner>);

fn gone() -> Problem {
    Problem::new(503, "WM5004", "The module is off", "the server is stopping")
}

impl HostApi for Api {
    type Ctx = Claims;

    async fn hello(&self, c: Claims) -> Result<HostInfo, Problem> {
        Ok(HostInfo {
            host: "WittyMediaServer".into(),
            version: self.0.upgrade().ok_or_else(gone)?.version.clone(),
            api: witty_schemas::API.into(),
            module: c.module,
            process: c.process,
            capabilities: c.capabilities,
        })
    }

    async fn renew_token(&self, c: Claims) -> Result<Token, Problem> {
        let (token, expires) = self.0.upgrade().ok_or_else(gone)?.signer.mint(c, token::PROCESS);
        Ok(Token { token, expires })
    }

    async fn grants(&self, c: Claims) -> Result<Grants, Problem> {
        let inner = self.0.upgrade().ok_or_else(gone)?;
        let running =
            inner.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned().ok_or_else(gone)?;
        let one = |p: &witty_manifest::Permission| Grant {
            capability: p.capability.clone(),
            granted: c.capabilities.contains(&p.capability),
            hosts: p.hosts.clone(),
            programs: p.programs.clone(),
            devices: p.devices.clone(),
            features: p.features.clone(),
            libraries: p.libraries.clone(),
            // The ports the manifest asked for; an administrator moving them comes with RS5d.
            ports: p
                .ports
                .iter()
                .map(|r| witty_api::host::PortRange {
                    protocol: if r.protocol == "tcp" {
                        witty_api::host::PortRangeProtocol::Tcp
                    } else {
                        witty_api::host::PortRangeProtocol::Udp
                    },
                    from: i64::from(r.from),
                    to: i64::from(r.to),
                })
                .collect(),
        };
        Ok(Grants { grants: running.manifest.permissions.iter().map(one).collect() })
    }
}
