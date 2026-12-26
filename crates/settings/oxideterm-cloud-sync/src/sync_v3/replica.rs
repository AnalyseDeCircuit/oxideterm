// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use anyhow::{Result, bail};
use automerge::{ActorId, AutoCommit, ROOT, ReadDoc, ScalarValue, transaction::Transactable};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::model::{FieldValue, SyncCandidate, SyncConflict, SyncField, SyncResource, SyncValues};
use super::publication::PublicationSchema;

#[derive(Clone, Serialize, Deserialize)]
pub struct ReplicaSnapshot {
    pub(super) schema: PublicationSchema,
    document: Arc<Vec<u8>>,
    // Only clones of this immutable snapshot share validation. Never trust a persisted flag.
    #[serde(skip)]
    validated: Arc<OnceLock<()>>,
    values: Arc<BTreeMap<String, FieldValue>>,
}

pub struct SyncReplica {
    schema: PublicationSchema,
    document: AutoCommit,
    values: Arc<BTreeMap<String, FieldValue>>,
}

impl ReplicaSnapshot {
    pub(super) fn validate(&self) -> Result<()> {
        if self.validated.get().is_none() {
            SyncReplica::load(self.clone(), Uuid::nil())?;
        }
        Ok(())
    }

    pub(super) fn document_digest(&self) -> String {
        super::model::content_digest(&self.document)
    }
}

impl SyncReplica {
    pub fn new(writer: Uuid) -> Self {
        let mut document = AutoCommit::new();
        document.set_actor(ActorId::from(writer.as_bytes().as_slice()));
        Self {
            schema: PublicationSchema::V3,
            document,
            values: Arc::default(),
        }
    }

    pub fn load(snapshot: ReplicaSnapshot, writer: Uuid) -> Result<Self> {
        let mut document = AutoCommit::load(&snapshot.document)
            .map_err(|_| anyhow::anyhow!("Invalid cloud sync causal history"))?;
        document.set_actor(ActorId::from(writer.as_bytes().as_slice()));
        let replica = Self {
            schema: snapshot.schema,
            document,
            values: snapshot.values,
        };
        if snapshot.validated.get().is_none() {
            replica.validate()?;
            let _ = snapshot.validated.set(());
        }
        Ok(replica)
    }

    pub fn snapshot(&mut self) -> ReplicaSnapshot {
        ReplicaSnapshot {
            schema: self.schema,
            document: Arc::new(self.document.save()),
            validated: Arc::default(),
            values: self.values.clone(),
        }
    }

    pub fn merge(&mut self, remote: ReplicaSnapshot) -> Result<()> {
        self.merge_replica(Self::load(remote, Uuid::nil())?)
    }

    pub(crate) fn merge_replica(&mut self, mut incoming: Self) -> Result<()> {
        let writer = self.document.get_actor().clone();
        self.document
            .merge(&mut incoming.document)
            .map_err(|_| anyhow::anyhow!("Cannot merge cloud sync causal history"))?;
        self.document.set_actor(writer);
        self.schema = self.schema.max(incoming.schema);
        if self.values.is_empty() {
            self.values = incoming.values;
        } else if !incoming.values.is_empty() {
            Arc::make_mut(&mut self.values).extend(Arc::unwrap_or_clone(incoming.values));
        }
        Ok(())
    }

    pub fn conflicts(&self) -> Result<Vec<SyncConflict>> {
        let mut conflicts = Vec::new();
        for key in self.document.keys(ROOT) {
            let field = SyncField::from_key(&key)?;
            if !field.is_presence() {
                let presence =
                    self.candidates(&SyncField::presence(field.resource.clone()).key()?)?;
                if distinct_values(&presence) > 1
                    || presence.first().is_some_and(|candidate| {
                        self.candidate_value(candidate)
                            .is_some_and(|value| value.decode::<bool>().ok() == Some(false))
                    })
                {
                    continue;
                }
            }
            let candidates = self.candidates(&key)?;
            if distinct_values(&candidates) > 1 {
                conflicts.push(SyncConflict { field, candidates });
            }
        }
        Ok(conflicts)
    }

    pub fn candidate_value(&self, candidate: &SyncCandidate) -> Option<&FieldValue> {
        candidate
            .value_digest
            .as_ref()
            .and_then(|digest| self.values.get(digest))
    }

    /// An unresolved new profile lacks a local record, but may already have a unique name.
    pub(crate) fn unambiguous_value(&self, field: &SyncField) -> Result<Option<&FieldValue>> {
        let candidates = self.candidates(&field.key()?)?;
        if distinct_values(&candidates) != 1 {
            return Ok(None);
        }
        Ok(self.candidate_value(&candidates[0]))
    }

    /// Compare against what actually reached the domain stores, not the CRDT's
    /// arbitrary displayed winner. Otherwise retained local conflicts become writes.
    pub fn capture_local(
        &mut self,
        previous: &SyncValues,
        current: &SyncValues,
        selected: &BTreeSet<SyncResource>,
    ) -> Result<bool> {
        self.capture_scoped(previous, current, selected, |_| true)
    }

    pub(crate) fn capture_scoped(
        &mut self,
        previous: &SyncValues,
        current: &SyncValues,
        selected: &BTreeSet<SyncResource>,
        enabled: impl Fn(&SyncField) -> bool,
    ) -> Result<bool> {
        let conflicts = self.conflicts()?;
        let blocked_fields = conflicts
            .iter()
            .map(|conflict| &conflict.field)
            .collect::<BTreeSet<_>>();
        let blocked_records = conflicts
            .iter()
            .filter(|conflict| conflict.field.is_presence())
            .map(|conflict| &conflict.field.resource)
            .collect::<BTreeSet<_>>();
        let keys = previous
            .keys()
            .chain(current.keys())
            .collect::<BTreeSet<_>>();
        let mut changed_records = BTreeSet::new();
        let mut deleted_records = BTreeSet::new();
        for resource in selected {
            let presence = SyncField::presence(resource.clone());
            let was_present = previous
                .get(&presence)
                .map(|value| value.decode::<bool>())
                .transpose()?
                .unwrap_or(false);
            let is_present = current
                .get(&presence)
                .map(|value| value.decode::<bool>())
                .transpose()?
                .unwrap_or(false);
            if !is_present && was_present && !blocked_records.contains(resource) {
                // Deleting the entity must not also delete all of its fields:
                // retaining those values lets a concurrent edit be recovered.
                self.write(&presence, Some(&FieldValue::encode(&false)?))?;
                deleted_records.insert(resource.clone());
                changed_records.insert(resource.clone());
            }
        }
        for field in keys {
            if !enabled(field)
                || !selected.contains(&field.resource)
                || blocked_records.contains(&field.resource)
                || deleted_records.contains(&field.resource)
                || blocked_fields.contains(field)
                || previous.get(field) == current.get(field)
            {
                continue;
            }
            if field.is_presence() {
                // Absence in a selected, previously materialized record is an
                // explicit deletion. Unselected records never enter this branch.
                let present = current
                    .get(field)
                    .map(|value| value.decode::<bool>())
                    .transpose()?
                    .unwrap_or(false);
                self.write(field, Some(&FieldValue::encode(&present)?))?;
            } else {
                self.write(field, current.get(field))?;
            }
            changed_records.insert(field.resource.clone());
        }
        for resource in &changed_records {
            let presence = SyncField::presence(resource.clone());
            if current
                .get(&presence)
                .map(|value| value.decode::<bool>())
                .transpose()?
                .unwrap_or(false)
            {
                self.write(&presence, Some(&FieldValue::encode(&true)?))?;
            }
        }
        self.document.commit();
        Ok(!changed_records.is_empty())
    }

    pub fn materialize(
        &self,
        local: &SyncValues,
        selected: &BTreeSet<SyncResource>,
    ) -> Result<SyncValues> {
        let mut deleted = BTreeSet::new();
        let mut present = BTreeSet::new();
        for resource in selected {
            let presence = SyncField::presence(resource.clone());
            let candidates = self.candidates(&presence.key()?)?;
            if distinct_values(&candidates) != 1 {
                continue;
            }
            if self
                .candidate_value(&candidates[0])
                .ok_or_else(|| anyhow::anyhow!("Missing sync record presence"))?
                .decode::<bool>()?
            {
                present.insert(resource);
            } else {
                deleted.insert(resource);
            }
        }

        // Resolve each register once. A new record with any ambiguous field must wait
        // as a whole, whereas existing records keep only their ambiguous local fields.
        let mut changes = Vec::new();
        let mut incomplete = BTreeSet::new();
        for key in self.document.keys(ROOT) {
            let field = SyncField::from_key(&key)?;
            if !present.contains(&field.resource) {
                continue;
            }
            let candidates = self.candidates(&key)?;
            if candidates.is_empty() {
                continue;
            }
            if distinct_values(&candidates) > 1 {
                if !local.contains_key(&SyncField::presence(field.resource.clone())) {
                    incomplete.insert(field.resource);
                }
                continue;
            }
            changes.push((field, self.candidate_value(&candidates[0])));
        }
        let mut result: SyncValues = local
            .iter()
            .filter(|(field, _)| !deleted.contains(&field.resource))
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect();
        for (field, value) in changes {
            if incomplete.contains(&field.resource) {
                continue;
            }
            if let Some(value) = value {
                result.insert(field, value.clone());
            } else {
                result.remove(&field);
            }
        }
        Ok(result)
    }

    pub fn resolve(&mut self, conflict: &SyncConflict, choice: Option<&FieldValue>) -> Result<()> {
        let key = conflict.field.key()?;
        if self.candidates(&key)? != conflict.candidates {
            bail!("Sync conflict changed; refresh before resolving it");
        }
        if conflict.field.is_presence() {
            choice
                .ok_or_else(|| anyhow::anyhow!("A record resolution requires a presence value"))?
                .decode::<bool>()?;
        }
        self.write(&conflict.field, choice)?;
        self.document.commit();
        Ok(())
    }

    pub fn resources(&self) -> Result<BTreeSet<SyncResource>> {
        self.document
            .keys(ROOT)
            .map(|key| SyncField::from_key(&key).map(|field| field.resource))
            .collect()
    }

    /// Explicit directional synchronization replaces only the user's selected fields.
    pub(crate) fn replace_fields(
        &mut self,
        values: &SyncValues,
        fields: &BTreeSet<SyncField>,
    ) -> Result<()> {
        for field in fields {
            if field.is_presence() {
                let present = values
                    .get(field)
                    .map(|value| value.decode::<bool>())
                    .transpose()?
                    .unwrap_or(false);
                self.write(field, Some(&FieldValue::encode(&present)?))?;
            } else if values.contains_key(&SyncField::presence(field.resource.clone())) {
                self.write(field, values.get(field))?;
            }
        }
        self.document.commit();
        Ok(())
    }

    pub(crate) fn fields(&self) -> Result<BTreeSet<SyncField>> {
        self.document
            .keys(ROOT)
            .map(|key| SyncField::from_key(&key))
            .collect()
    }

    fn write(&mut self, field: &SyncField, value: Option<&FieldValue>) -> Result<()> {
        // Snapshots retain history even after a binding is removed or a conflict resolved.
        if self.schema == PublicationSchema::V3 && super::mapping::requires_v4(field, value)? {
            self.schema = PublicationSchema::V4;
        }
        let scalar = if let Some(value) = value {
            let digest = value.digest();
            Arc::make_mut(&mut self.values).insert(digest.clone(), value.clone());
            // Automerge elides a put equal to the visible value. Each accepted
            // write needs an identity so an edit can reaffirm record presence
            // concurrently with a deletion, even when presence was already true.
            ScalarValue::Str(format!("{digest}:{}", Uuid::new_v4()).into())
        } else {
            ScalarValue::Null
        };
        self.document
            .put(ROOT, field.key()?, scalar)
            .map_err(|_| anyhow::anyhow!("Cannot record cloud sync change"))?;
        Ok(())
    }

    fn candidates(&self, key: &str) -> Result<Vec<SyncCandidate>> {
        let mut candidates = self
            .document
            .get_all(ROOT, key)
            .map_err(|_| anyhow::anyhow!("Invalid sync register"))?
            .into_iter()
            .map(|(value, operation)| {
                let value_digest = if let Some(reference) = value.as_str() {
                    let (digest, write_id) = reference
                        .split_once(':')
                        .ok_or_else(|| anyhow::anyhow!("Invalid sync value reference"))?;
                    Uuid::parse_str(write_id)
                        .map_err(|_| anyhow::anyhow!("Invalid sync write identity"))?;
                    Some(digest.to_string())
                } else if value
                    == automerge::Value::Scalar(std::borrow::Cow::Owned(ScalarValue::Null))
                {
                    None
                } else {
                    bail!("Invalid sync register value");
                };
                Ok(SyncCandidate {
                    operation: operation.to_string(),
                    value_digest,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        candidates.sort_by(|left, right| left.operation.cmp(&right.operation));
        Ok(candidates)
    }

    fn validate(&self) -> Result<()> {
        for (digest, value) in self.values.iter() {
            if value.digest() != *digest {
                bail!("Cloud sync value digest mismatch");
            }
        }
        for key in self.document.keys(ROOT) {
            let field = SyncField::from_key(&key)?;
            let preference = field.host_tool_field()?;
            for candidate in self.candidates(&key)? {
                if let Some(digest) = &candidate.value_digest {
                    let value = self
                        .values
                        .get(digest)
                        .ok_or_else(|| anyhow::anyhow!("Cloud sync value is missing"))?;
                    if field.is_presence() {
                        value.decode::<bool>()?;
                    } else if let Some(preference) = preference {
                        preference.decode(value)?;
                    }
                } else if field.is_presence() {
                    bail!("Invalid sync record presence");
                }
            }
            if self
                .candidates(&SyncField::presence(field.resource).key()?)?
                .is_empty()
            {
                bail!("Cloud sync record has no presence state");
            }
        }
        Ok(())
    }
}

fn distinct_values(candidates: &[SyncCandidate]) -> usize {
    candidates
        .iter()
        .map(|candidate| &candidate.value_digest)
        .collect::<BTreeSet<_>>()
        .len()
}
