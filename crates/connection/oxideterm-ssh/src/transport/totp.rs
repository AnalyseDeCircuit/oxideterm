use super::*;
use oxideterm_connections::{
    TotpBinding,
    totp::{
        TotpReplayKey, TotpReplayTracker, TotpStepClaim, global_totp_replay_tracker,
        validate_totp_pattern,
    },
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct TotpPromptHandler<'a> {
    pub binding: TotpBinding,
    pub manual: Option<&'a dyn SshPromptHandler>,
    pub submitted: AtomicBool,
}

const QUEUE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
type Turn = tokio::sync::OwnedMutexGuard<()>;

fn now_since_epoch() -> Result<Duration, SshPromptError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| SshPromptError::Failed("system clock before UNIX epoch".into()))
}

// A queued or in-flight handshake owns the only strong references. Tokio removes
// cancelled waiters from its FIFO without reserving a future period for them.
fn credential_queue(key: &TotpReplayKey) -> Arc<tokio::sync::Mutex<()>> {
    use std::sync::{LazyLock, Weak};
    type Queues = HashMap<TotpReplayKey, Weak<tokio::sync::Mutex<()>>>;
    static QUEUES: LazyLock<parking_lot::Mutex<Queues>> = LazyLock::new(Default::default);
    let mut queues = QUEUES.lock();
    if let Some(queue) = queues.get(key).and_then(Weak::upgrade) {
        return queue;
    }
    queues.retain(|_, queue| queue.strong_count() != 0);
    let queue = Arc::new(tokio::sync::Mutex::new(()));
    queues.insert(key.clone(), Arc::downgrade(&queue));
    queue
}

async fn wait_for_turn(
    tracker: &TotpReplayTracker,
    key: &TotpReplayKey,
    prevent_reuse: bool,
    now: impl Fn() -> Result<Duration, SshPromptError>,
    queued: impl Fn(),
) -> Result<Option<Turn>, SshPromptError> {
    if !prevent_reuse {
        return Ok(None);
    }
    let queue = credential_queue(key);
    timeout(QUEUE_TIMEOUT, async {
        let turn = match queue.clone().try_lock_owned() {
            Ok(turn) => turn,
            Err(_) => {
                queued();
                queue.lock_owned().await
            }
        };
        while let Some(wait) = tracker.remaining_wait(key, now()?) {
            queued();
            tokio::time::sleep(wait).await;
        }
        Ok(Some(turn))
    })
    .await
    .unwrap_or(Err(SshPromptError::Timeout))
}

impl SshTransportClient {
    // Acquire only after transport reuse has been ruled out. No seed or OTP is
    // resolved until a matching challenge arrives on this physical connection.
    pub(super) async fn totp_turn(
        &self,
        binding: Option<&TotpBinding>,
    ) -> Result<Option<Turn>, SshTransportError> {
        let Some(binding) = binding.cloned() else {
            return Ok(None);
        };
        let metadata = tokio::task::spawn_blocking(move || binding.metadata())
            .await
            .map_err(|_| {
                SshTransportError::AuthenticationFailed("TOTP metadata lookup failed".into())
            })?;
        // A disabled or removed binding still allows the existing manual prompt flow.
        let Ok(credential) = metadata else {
            return Ok(None);
        };
        wait_for_turn(
            global_totp_replay_tracker(),
            &credential.replay_key(),
            credential.prevent_reuse,
            now_since_epoch,
            || self.report_connection_progress(ConnectionTraceStage::Queued),
        )
        .await
        .map_err(|error| {
            SshTransportError::AuthenticationFailed(match error {
                SshPromptError::Timeout => "TOTP queue timed out".into(),
                other => other.to_string(),
            })
        })
    }
}

pub(super) async fn matches_bound_prompt(binding: Option<&TotpBinding>, prompt: &str) -> bool {
    let Some(binding) = binding.cloned() else {
        return false;
    };
    let Ok(Ok(credential)) = tokio::task::spawn_blocking(move || binding.metadata()).await else {
        return false;
    };
    validate_totp_pattern(&credential.prompt_pattern).is_ok_and(|pattern| pattern.is_match(prompt))
}

fn autofill_prompt_index(
    request: &KeyboardInteractivePromptRequest,
    pattern: &str,
) -> Option<usize> {
    let pattern = validate_totp_pattern(pattern).ok()?;
    // Echo controls input display, not its purpose. JumpServer requests visible OTP input.
    let mut matches = request
        .prompts
        .iter()
        .enumerate()
        .filter(|(_, p)| pattern.is_match(&p.prompt));
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

impl SshPromptHandler for TotpPromptHandler<'_> {
    fn keyboard_interactive(
        &self,
        request: KeyboardInteractivePromptRequest,
    ) -> Pin<
        Box<dyn Future<Output = Result<KeyboardInteractiveResponses, SshPromptError>> + Send + '_>,
    > {
        Box::pin(async move {
            let manual = |request| async move {
                match self.manual {
                    Some(handler) => handler.keyboard_interactive(request).await,
                    None => Err(SshPromptError::Failed(
                        "SSH authentication requires manual input".into(),
                    )),
                }
            };
            if self.submitted.load(Ordering::Acquire) {
                return manual(request).await;
            }
            let binding = self.binding.clone();
            let metadata = tokio::task::spawn_blocking(move || binding.metadata()).await;
            let Ok(Ok(credential)) = metadata else {
                return manual(request).await;
            };
            let Some(index) = autofill_prompt_index(&request, &credential.prompt_pattern) else {
                return manual(request).await;
            };
            let mut remaining = request.clone();
            remaining.prompts.remove(index);
            let mut answers = if remaining.prompts.is_empty() {
                Zeroizing::new(Vec::new())
            } else {
                manual(remaining).await?
            };
            if answers.len() + 1 != request.prompts.len() {
                return Err(SshPromptError::Failed(
                    "SSH authentication response count mismatch".into(),
                ));
            }
            // Recheck the live binding after any queue or manual input delay. Only
            // a delivered auto-answer consumes a step, never a failed or cancelled lookup.
            let binding = self.binding.clone();
            let expected = credential.clone();
            let generated = tokio::task::spawn_blocking(move || {
                let (current, generator) = binding.resolve().ok()?;
                if current != expected {
                    return None;
                }
                let timestamp = now_since_epoch().ok()?.as_secs();
                Some((timestamp, generator.generate(timestamp)))
            })
            .await;
            let Ok(Some((timestamp, code))) = generated else {
                return manual(request).await;
            };
            let period = credential.parameters.period.max(1);
            let now = now_since_epoch()?;
            if now.as_secs() / period != timestamp / period {
                return Err(SshPromptError::Failed(
                    "TOTP period changed during generation".into(),
                ));
            }
            if credential.prevent_reuse
                && !matches!(
                    global_totp_replay_tracker().try_claim_step(&credential.replay_key(), now),
                    TotpStepClaim::Claimed { .. }
                )
            {
                // A clock rollback or live policy edit must not bypass replay protection.
                return Err(SshPromptError::Failed("TOTP period already used".into()));
            }
            answers.insert(index, code.to_string());
            self.submitted.store(true, Ordering::Release);
            Ok(answers)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connections::totp::DEFAULT_TOTP_PROMPT;

    #[test]
    fn totp_prompt_selection_requires_one_match_regardless_of_echo() {
        let mut request = KeyboardInteractivePromptRequest {
            flow_id: "auth-flow".into(),
            name: "Authentication".into(),
            instructions: String::new(),
            chained: true,
            prompts: vec![
                KeyboardInteractivePrompt {
                    prompt: "Password:".into(),
                    echo: false,
                },
                KeyboardInteractivePrompt {
                    prompt: "MFA CODE:".into(),
                    echo: false,
                },
                KeyboardInteractivePrompt {
                    prompt: "Account:".into(),
                    echo: true,
                },
            ],
        };
        assert_eq!(
            autofill_prompt_index(&request, DEFAULT_TOTP_PROMPT),
            Some(1)
        );
        request.prompts[1].echo = true;
        for pattern in [DEFAULT_TOTP_PROMPT, r".*OTP.*"] {
            request.prompts[1].prompt = "[OTP Code]: ".into();
            assert_eq!(autofill_prompt_index(&request, pattern), Some(1));
        }
        request.prompts.push(KeyboardInteractivePrompt {
            prompt: "OTP:".into(),
            echo: false,
        });
        assert_eq!(autofill_prompt_index(&request, DEFAULT_TOTP_PROMPT), None);
        request.prompts.truncate(1);
        assert_eq!(autofill_prompt_index(&request, DEFAULT_TOTP_PROMPT), None);
        request.prompts[0].prompt = "Enter your company token: ".into();
        assert_eq!(
            autofill_prompt_index(&request, r"^Enter your company token: ?$"),
            Some(0)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_totp_wait_advances_to_next_step_and_respects_cancellation() {
        use oxideterm_connections::totp::{TotpGenerator, TotpParameters};
        let tracker = Arc::new(TotpReplayTracker::default());
        let start = Instant::now();
        let clock = move || Ok(Duration::from_secs(24) + start.elapsed());
        let key = TotpReplayKey {
            credential_id: "fifo-bastion".into(),
            secret_revision: "one".into(),
            period: 30,
        };
        // The first connection has no matching challenge. Dropping its turn
        // must allow the first real prompt to use the current period.
        let gate = wait_for_turn(&tracker, &key, true, clock, || {})
            .await
            .unwrap();
        let mut jobs = Vec::new();
        for index in 0..6 {
            let tracker = tracker.clone();
            let key = key.clone();
            let (tx, rx) = oneshot::channel();
            jobs.push(tokio::spawn(async move {
                let _ = tx.send(());
                let _turn = wait_for_turn(&tracker, &key, true, clock, || {})
                    .await
                    .unwrap();
                let now = clock().unwrap();
                let TotpStepClaim::Claimed { unix_seconds, .. } = tracker.try_claim_step(&key, now)
                else {
                    panic!("handshake admitted before a fresh period");
                };
                (index, start.elapsed().as_secs(), unix_seconds)
            }));
            rx.await.unwrap();
        }
        let cancelled = jobs.remove(2);
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());
        let other = TotpReplayKey {
            credential_id: "other-bastion".into(),
            ..key.clone()
        };
        let _other = wait_for_turn(&tracker, &other, true, clock, || {})
            .await
            .unwrap();
        for _ in 0..5 {
            assert!(
                wait_for_turn(&tracker, &key, false, clock, || {})
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        drop(gate);
        let mut results = Vec::new();
        for job in jobs {
            results.push(job.await.unwrap());
        }
        assert_eq!(
            results,
            [
                (0, 0, 0),
                (1, 6, 30),
                (3, 36, 60),
                (4, 66, 90),
                (5, 96, 120)
            ]
        );
        let generator = TotpGenerator::parse(
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
            TotpParameters::default(),
        )
        .unwrap();
        assert_ne!(
            generator.generate(results[0].2).as_str(),
            generator.generate(results[1].2).as_str()
        );
        let _held = credential_queue(&key).lock_owned().await;
        assert!(matches!(
            wait_for_turn(&tracker, &key, true, clock, || {}).await,
            Err(SshPromptError::Timeout)
        ));
    }
}
