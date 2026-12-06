use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginProfileKind {
    Ssh,
    Mosh,
    Sftp,
    SecondarySftp,
}

#[derive(Clone, Copy)]
pub struct SshLoginEndpoint<'a> {
    pub kind: LoginProfileKind,
    pub id: &'a str,
    pub name: &'a str,
    pub slot: ConnectionCredentialSlot,
    pub username: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub auth: &'a SavedAuth,
    pub identity_agent: Option<&'a str>,
}

impl<'a> SshLoginEndpoint<'a> {
    fn with_hops(self, hops: &'a [SavedProxyHop]) -> impl Iterator<Item = Self> + 'a {
        std::iter::once(self).chain(hops.iter().enumerate().map(move |(index, hop)| Self {
            slot: ConnectionCredentialSlot::ProxyHop { index },
            username: &hop.username,
            host: &hop.host,
            port: hop.port,
            auth: &hop.auth,
            identity_agent: hop.identity_agent.as_deref(),
            ..self
        }))
    }
}

impl ConnectionStore {
    pub fn ssh_login_endpoints(&self) -> impl Iterator<Item = SshLoginEndpoint<'_>> {
        let ssh = self.connections().iter().flat_map(|c| {
            SshLoginEndpoint {
                kind: LoginProfileKind::Ssh,
                id: &c.id,
                name: &c.name,
                slot: ConnectionCredentialSlot::Primary,
                username: &c.username,
                host: &c.host,
                port: c.port,
                auth: &c.auth,
                identity_agent: c.options.identity_agent.as_deref(),
            }
            .with_hops(&c.proxy_chain)
        });
        let mosh = self.mosh_profiles().iter().flat_map(|p| {
            SshLoginEndpoint {
                kind: LoginProfileKind::Mosh,
                id: &p.id,
                name: &p.name,
                slot: ConnectionCredentialSlot::Primary,
                username: &p.username,
                host: &p.host,
                port: p.ssh_port,
                auth: &p.auth,
                identity_agent: p.identity_agent.as_deref(),
            }
            .with_hops(&p.proxy_chain)
        });
        let sftp = self.standalone_sftp_profiles().iter().flat_map(|p| {
            let first = SshLoginEndpoint {
                kind: LoginProfileKind::Sftp,
                id: &p.id,
                name: &p.name,
                slot: ConnectionCredentialSlot::Primary,
                username: &p.username,
                host: &p.host,
                port: p.port,
                auth: &p.auth,
                identity_agent: p.identity_agent.as_deref(),
            };
            first
                .with_hops(&p.proxy_chain)
                .chain(p.secondary_endpoint.iter().flat_map(move |e| {
                    SshLoginEndpoint {
                        kind: LoginProfileKind::SecondarySftp,
                        username: &e.username,
                        host: &e.host,
                        port: e.port,
                        auth: &e.auth,
                        identity_agent: e.identity_agent.as_deref(),
                        ..first
                    }
                    .with_hops(&e.proxy_chain)
                }))
        });
        ssh.chain(mosh).chain(sftp)
    }

    pub fn validate_ssh_login_route(&self, auth: &SavedAuth, hops: &[SavedProxyHop]) -> Result<()> {
        for id in std::iter::once(auth)
            .chain(hops.iter().map(|hop| &hop.auth))
            .filter_map(SavedAuth::shared_credential_id)
        {
            self.ssh_login_credential(id)
                .context("SSH login credential unavailable")?
                .validate()?;
        }
        Ok(())
    }

    pub fn saved_login_route_identity(
        &self,
        kind: LoginProfileKind,
        id: &str,
    ) -> Option<SavedSshIdentity> {
        match kind {
            LoginProfileKind::Ssh => self.saved_ssh_route_identity(id),
            LoginProfileKind::Mosh => SavedSshIdentity::mosh_route(self.get_mosh_profile(id)?),
            LoginProfileKind::Sftp | LoginProfileKind::SecondarySftp => {
                SavedSshIdentity::sftp_route(
                    self.get_standalone_sftp_profile(id)?,
                    kind == LoginProfileKind::SecondarySftp,
                )
            }
        }
    }

    pub fn login_promotion_identity(
        &self,
        kind: LoginProfileKind,
        id: &str,
    ) -> Option<SavedSshIdentity> {
        if kind == LoginProfileKind::Ssh {
            return self.saved_ssh_identity(id);
        }
        // Unlike a live transport, an editor also needs to detect changes to an inline secret
        // that retained its original protected-store reference.
        let stamp = match kind {
            LoginProfileKind::Mosh => self.get_mosh_profile(id)?.updated_at,
            _ => self.get_standalone_sftp_profile(id)?.updated_at,
        };
        self.saved_login_route_identity(kind, id)?
            .at_edit_time(stamp)
    }

    pub(super) fn replace_login_auth(
        &mut self,
        kind: LoginProfileKind,
        id: &str,
        slot: ConnectionCredentialSlot,
        auth: SavedAuth,
        time: Option<DateTime<Utc>>,
    ) -> Result<(SavedAuth, Option<DateTime<Utc>>)> {
        fn replace(
            primary: &mut SavedAuth,
            hops: &mut [SavedProxyHop],
            slot: ConnectionCredentialSlot,
            auth: SavedAuth,
        ) -> Result<SavedAuth> {
            let destination = match slot {
                ConnectionCredentialSlot::Primary => primary,
                ConnectionCredentialSlot::ProxyHop { index } => {
                    &mut hops.get_mut(index).context("SSH jump unavailable")?.auth
                }
                ConnectionCredentialSlot::UpstreamProxy => bail!("Not an SSH login endpoint"),
            };
            Ok(std::mem::replace(destination, auth))
        }
        match kind {
            LoginProfileKind::Ssh => {
                let p = self
                    .data
                    .connections
                    .iter_mut()
                    .find(|p| p.id == id)
                    .context("SSH profile unavailable")?;
                Ok((
                    replace(&mut p.auth, &mut p.proxy_chain, slot, auth)?,
                    std::mem::replace(&mut p.updated_at, time),
                ))
            }
            LoginProfileKind::Mosh => {
                let p = self
                    .data
                    .mosh_profiles
                    .iter_mut()
                    .find(|p| p.id == id)
                    .context("Mosh profile unavailable")?;
                let time = time.context("Missing Mosh edit time")?;
                Ok((
                    replace(&mut p.auth, &mut p.proxy_chain, slot, auth)?,
                    Some(std::mem::replace(&mut p.updated_at, time)),
                ))
            }
            LoginProfileKind::Sftp | LoginProfileKind::SecondarySftp => {
                let p = self
                    .data
                    .standalone_sftp_profiles
                    .iter_mut()
                    .find(|p| p.id == id)
                    .context("SFTP profile unavailable")?;
                let time = time.context("Missing SFTP edit time")?;
                let previous = if kind == LoginProfileKind::SecondarySftp {
                    let e = p
                        .secondary_endpoint
                        .as_mut()
                        .context("SFTP endpoint unavailable")?;
                    replace(&mut e.auth, &mut e.proxy_chain, slot, auth)?
                } else {
                    replace(&mut p.auth, &mut p.proxy_chain, slot, auth)?
                };
                Ok((previous, Some(std::mem::replace(&mut p.updated_at, time))))
            }
        }
    }
}
