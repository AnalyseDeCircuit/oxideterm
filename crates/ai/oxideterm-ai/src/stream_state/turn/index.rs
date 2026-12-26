use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Slots {
    card: Option<usize>,
    call: Option<usize>,
    result: Option<usize>,
    round: Option<(usize, usize)>,
}

/// One instance per active assistant stream. Text appends do not change
/// existing positions. Cancellation and branch changes drop the stream owner.
#[derive(Default)]
pub struct TurnToolIndex {
    initialized: bool,
    slots: HashMap<String, Slots>,
    rounds: HashMap<String, usize>,
    finished: HashSet<usize>,
    latest: Option<(usize, i64)>,
}

impl TurnToolIndex {
    fn initialize(&mut self, m: &AiChatMessage) {
        self.initialized = true;
        for (i, call) in m.tool_calls.iter().enumerate() {
            if let Some(id) = call["id"].as_str() {
                self.slots.entry(id.into()).or_default().card = Some(i);
            }
        }
        let Some(turn) = m.turn.as_ref() else {
            return;
        };
        for (i, round) in turn["toolRounds"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let (Some(id), Some(n)) = (round["id"].as_str(), round["round"].as_i64()) {
                self.rounds.insert(id.into(), i);
                if self.latest.is_none_or(|(_, prev)| prev <= n) {
                    self.latest = Some((i, n));
                }
                for (j, call) in round["toolCalls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    if let Some(id) = call["id"].as_str() {
                        self.slots
                            .entry(id.into())
                            .or_default()
                            .round
                            .get_or_insert((i, j));
                    }
                }
            }
        }
        for (i, part) in turn["parts"].as_array().into_iter().flatten().enumerate() {
            match part["type"].as_str() {
                Some("tool_call") => {
                    if let Some(id) = part["id"].as_str() {
                        self.slots.entry(id.into()).or_default().call = Some(i);
                    }
                }
                Some("tool_result") => {
                    if let Some(id) = part["toolCallId"].as_str() {
                        let slot = self.slots.entry(id.into()).or_default();
                        slot.result = Some(i);
                        if let Some((r, _)) = slot.round {
                            self.finished.insert(r);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        m: &mut AiChatMessage,
        id: &str,
        name: &str,
        args: &str,
        status: &str,
        preview: Option<&str>,
        generation: Option<u64>,
        result: Option<&Value>,
        risk: Option<&str>,
        summary: Option<&str>,
        explicit: Option<&str>,
        number: Option<i64>,
    ) -> (String, i64) {
        ensure_ai_turn(m);
        if !self.initialized {
            self.initialize(m);
        }
        let slot = self.slots.entry(id.into()).or_default();
        let card = *slot.card.get_or_insert_with(|| {
            m.tool_calls.push(json!({"id":id,"result":null}));
            m.tool_calls.len() - 1
        });
        let value = &mut m.tool_calls[card];
        value["name"] = name.into();
        value["arguments"] = args.into();
        value["status"] = status.into();
        if let Some(gen_id) = generation {
            value["approvalGeneration"] = gen_id.into();
        }
        if let Some(v) = result {
            value["result"] = v.clone();
        }
        if let Some(v) = risk {
            value["risk"] = v.into();
        }
        if let Some(v) = summary {
            value["summary"] = v.into();
        }
        let turn = m.turn.as_mut().unwrap();
        let parts = turn["parts"].as_array_mut().unwrap();
        if explicit.is_none() {
            let pos = *slot.call.get_or_insert_with(|| {
                parts.push(json!({"type":"tool_call","id":id}));
                parts.len() - 1
            });
            let part = &mut parts[pos];
            part["name"] = name.into();
            part["argumentsText"] = args.into();
            part["status"] = preview.unwrap_or("complete").into();
        }
        if let Some(result) = result {
            let pos = *slot.result.get_or_insert_with(|| {
                parts.push(json!({"type":"tool_result","toolCallId":id}));
                parts.len() - 1
            });
            let part = &mut parts[pos];
            part["toolName"] = name.into();
            part["success"] = result["ok"]
                .as_bool()
                .unwrap_or(status == "completed")
                .into();
            // The live card owns the sanitized result. Reconstitute the transport
            // fields at the persistence boundary, not on every live update.
            if let Some(object) = part.as_object_mut() {
                object.remove("output");
                object.remove("envelope");
            }
        }
        let rounds = turn["toolRounds"].as_array_mut().unwrap();
        let existing = slot.round.map(|(r, _)| r);
        let (rid, n) = if let Some(rid) = explicit {
            (
                rid.to_owned(),
                number
                    .or_else(|| existing.and_then(|r| rounds[r]["round"].as_i64()))
                    .unwrap_or(1),
            )
        } else if let Some(r) = existing {
            (
                rounds[r]["id"].as_str().unwrap().to_owned(),
                rounds[r]["round"].as_i64().unwrap(),
            )
        } else if let Some((r, n)) = self.latest
            && !self.finished.contains(&r)
        {
            (rounds[r]["id"].as_str().unwrap().to_owned(), n)
        } else {
            let n = self.latest.map_or(1, |(_, n)| n.saturating_add(1));
            (format!("{}-round-{n}", m.id), n)
        };
        let r = *self.rounds.entry(rid.clone()).or_insert_with(|| {
            rounds.push(json!({"id":rid,"round":n,"timestamp":m.timestamp_ms,"toolCalls":[]}));
            rounds.len() - 1
        });
        if self.latest.is_none_or(|(_, last)| last < n) {
            self.latest = Some((r, n));
        }
        let calls = rounds[r]["toolCalls"].as_array_mut().unwrap();
        let j = match slot.round {
            Some((prev, j)) if prev == r => j,
            _ => {
                calls.push(json!({"id":id}));
                calls.len() - 1
            }
        };
        slot.round = Some((r, j));
        if slot.result.is_some() {
            self.finished.insert(r);
        }
        let call = &mut calls[j];
        call["name"] = name.into();
        call["argumentsText"] = args.into();
        if explicit.is_none() && preview.is_none() {
            call["executionState"] = "pending".into();
        }
        if let Some((key, v)) = round_state(preview.unwrap_or(status)) {
            call[key] = v.into();
        }
        if turn["pendingSummaries"]
            .as_array()
            .is_some_and(|p| !p.is_empty())
        {
            normalize_ai_pending_summaries(m);
        }
        (rid, n)
    }
}

/// Expand only parts with a matching card. Imported or replay-only parts
/// already carry their own envelope and must remain unchanged.
pub fn restore_tool_payloads(message: &mut AiChatMessage) {
    let Some(parts) = message
        .turn
        .as_mut()
        .and_then(|t| t.get_mut("parts"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    restore_result_parts(parts, &message.tool_calls);
}
pub fn restore_result_parts(parts: &mut [Value], calls: &[Value]) {
    let results: HashMap<_, _> = calls
        .iter()
        .filter_map(|c| {
            Some((
                c.get("id")?.as_str()?,
                c.get("result").filter(|v| !v.is_null())?,
            ))
        })
        .collect();
    for part in parts {
        if part["type"] != "tool_result"
            || part.get("envelope").is_some()
            || part.get("output").is_some()
        {
            continue;
        }
        if let Some(&result) = part["toolCallId"].as_str().and_then(|id| results.get(id)) {
            part["output"] = Value::String(
                result["output"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| serde_json::to_string_pretty(result).unwrap_or_default()),
            );
            part["envelope"] = result.clone();
        }
    }
}
