use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileKind {
    Connection,
    Serial,
    Container,
    Ble,
    Telnet,
    Mosh,
    Et,
    StandaloneSftp,
    RemoteDesktop,
    Ftp,
    Plugin,
    LocalTerminal,
    Sqlite,
}

impl ConnectionStore {
    /// One catalog commit per selection. Only a durable deletion authorizes
    /// retiring a credential; a failed cleanup remains queued across restarts.
    pub fn delete_profiles(&mut self, targets: &[(ProfileKind, &str)]) -> Result<Vec<bool>> {
        use ProfileKind::*;
        if targets.is_empty() {
            return Ok(Vec::new());
        }
        let gate = self.revision.gate.clone();
        let generation = gate.lock();
        self.refresh_for_write(generation.get())?;
        let mut indexes =
            std::collections::HashMap::<_, std::collections::HashMap<&str, usize>>::new();
        let mut audits = Vec::with_capacity(targets.len());
        for (index, &(kind, id)) in targets.iter().enumerate() {
            indexes.entry(kind).or_default().entry(id).or_insert(index);
            audits.push(oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Configuration,
                "configuration_delete",
                Some(id),
                (kind == Ftp).then_some("ftp_profile"),
            ));
        }
        let previous = self.data.clone();
        let mut changed = vec![false; targets.len()];
        let mut secrets = HashSet::new();
        let mut privilege = HashSet::new();
        let now = Utc::now();
        let data = &mut *self.data;
        // Group by protocol: IDs are not globally unique across catalogs.
        macro_rules! remove {
            ($kind:ident, $records:ident, $tombstones:ident, $row:ident, $cleanup:block) => {
                if let Some(ids) = indexes.get(&$kind) {
                    let mut removed = Vec::new();
                    data.$records.retain(|$row| {
                        let Some(&index) = ids.get($row.id.as_str()) else {
                            return true;
                        };
                        if !changed[index] {
                            removed.push($row.id.clone());
                        }
                        changed[index] = true;
                        $cleanup
                        false
                    });
                    if !removed.is_empty() {
                        let mut tombstones = active_connection_tombstones(&data.$tombstones);
                        tombstones.retain(|entry| {
                            !ids.get(entry.id.as_str()).is_some_and(|&i| changed[i])
                        });
                        tombstones.extend(removed.into_iter().map(|id| DeletedConnectionTombstone {
                            id,
                            deleted_at: now,
                        }));
                        data.$tombstones = tombstones;
                    }
                }
            }
        }
        remove!(Connection, connections, connection_tombstones, p, {
            secrets.extend(collect_connection_keychain_ids(p));
            privilege.extend(collect_privilege_keychain_ids(p));
            data.ssh_identity_generations.remove(&p.id);
        });
        remove!(Serial, serial_profiles, serial_tombstones, p, {});
        remove!(Container, container_profiles, container_tombstones, p, {});
        remove!(Sqlite, sqlite_profiles, sqlite_tombstones, p, {});
        remove!(Ble, ble_profiles, ble_tombstones, p, {});
        remove!(
            LocalTerminal,
            local_terminal_profiles,
            local_terminal_tombstones,
            p,
            {}
        );
        remove!(Telnet, telnet_profiles, telnet_tombstones, p, {
            secrets.extend(collect_keychain_ids_for_upstream_proxy(&p.upstream_proxy));
        });
        remove!(Mosh, mosh_profiles, mosh_tombstones, p, {
            secrets.extend(collect_mosh_keychain_ids(p));
        });
        remove!(Et, et_profiles, et_tombstones, p, {
            secrets.extend(collect_et_keychain_ids(p));
        });
        remove!(
            StandaloneSftp,
            standalone_sftp_profiles,
            standalone_sftp_tombstones,
            p,
            {
                secrets.extend(collect_standalone_sftp_keychain_ids(p));
            }
        );
        remove!(
            RemoteDesktop,
            remote_desktop_profiles,
            remote_desktop_tombstones,
            p,
            {
                secrets.extend(collect_keychain_ids_for_upstream_proxy(&p.upstream_proxy));
                secrets.extend(p.credential_ref.clone());
            }
        );
        remove!(Ftp, ftp_profiles, ftp_tombstones, p, {
            secrets.extend(collect_keychain_ids_for_upstream_proxy(&p.upstream_proxy));
            secrets.extend(p.password_keychain_id.clone());
        });
        remove!(Plugin, plugin_profiles, plugin_tombstones, p, {
            secrets.extend(p.credential_refs.values().flatten().cloned());
        });
        if let Some(ids) = indexes.get(&Plugin) {
            data.cleared_credentials.retain(|target| !matches!(&target.owner,
                CredentialOwner::PluginConnection(id) if ids.get(id.as_str()).is_some_and(|&i|changed[i])));
        }
        let saved = if changed.contains(&true) {
            data.pending_keychain_cleanup.extend(secrets);
            data.pending_privilege_keychain_cleanup.extend(privilege);
            if indexes.contains_key(&Connection) || indexes.contains_key(&Ble) {
                self.normalize();
            }
            self.save()
        } else {
            Ok(())
        };
        for (audit, &removed) in audits.into_iter().zip(&changed) {
            audit.changed(&saved.as_ref().map(|_| removed));
        }
        if let Err(error) = saved {
            self.data = previous;
            return Err(error);
        }
        if changed.contains(&true) && self.retry_persisted_keychain_cleanup().is_err() {
            tracing::warn!("Credential cleanup checkpoint deferred");
        }
        Ok(changed)
    }
}
