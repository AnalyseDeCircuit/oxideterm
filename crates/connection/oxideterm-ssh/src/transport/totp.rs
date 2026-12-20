use super::*;
use oxideterm_connections::{
    TotpBinding,
    totp::{TotpReplayTracker, TotpStepClaim, global_totp_replay_tracker, validate_totp_pattern},
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct TotpPromptHandler<'a> {
    pub binding: TotpBinding,
    pub manual: Option<&'a dyn SshPromptHandler>,
    pub submitted: AtomicBool,
    pub cancel: Option<tokio_util::sync::CancellationToken>,
}

async fn claim_fresh_totp_step(
    tracker: &TotpReplayTracker,
    credential_id: &str,
    period_secs: u64,
    cancel: Option<&tokio_util::sync::CancellationToken>,
) -> Result<(u64, u64), SshPromptError> {
    claim_fresh_totp_step_with_clock(tracker, credential_id, period_secs, cancel, || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| SshPromptError::Failed("system clock before UNIX epoch".into()))
    })
    .await
}

async fn claim_fresh_totp_step_with_clock<F>(
    tracker: &TotpReplayTracker,
    credential_id: &str,
    period_secs: u64,
    cancel: Option<&tokio_util::sync::CancellationToken>,
    mut now_since_epoch: F,
) -> Result<(u64, u64), SshPromptError>
where
    F: FnMut() -> Result<Duration, SshPromptError>,
{
    loop {
        if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(SshPromptError::Cancelled);
        }
        let now = now_since_epoch()?;
        match tracker.try_claim_step(credential_id, period_secs, now) {
            TotpStepClaim::Claimed { step, unix_seconds } => return Ok((step, unix_seconds)),
            TotpStepClaim::Wait { wait, .. } => {
                // Only log non-secret credential metadata while waiting for the next OTP period.
                tracing::debug!(
                    credential_id,
                    wait_ms = wait.as_millis() as u64,
                    "Delaying concurrent TOTP authentication until next time-step"
                );
                let sleep = tokio::time::sleep(wait);
                match cancel {
                    Some(token) => {
                        tokio::select! {
                            biased;
                            _ = token.cancelled() => return Err(SshPromptError::Cancelled),
                            _ = sleep => {}
                        }
                    }
                    None => sleep.await,
                }
            }
        }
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
            // Claim an unused time-step before resolving the seed so no secret is
            // retained across an async replay wait, and concurrent logins to the
            // same bastion never submit identical OTP codes.
            let tracker = global_totp_replay_tracker();
            let (claimed_step, unix_seconds) = claim_fresh_totp_step(
                tracker,
                &credential.id,
                credential.parameters.period,
                self.cancel.as_ref(),
            )
            .await?;
            // Generate after manual answers arrive. A seed is never retained while
            // waiting for a dialog, and each physical authentication gets one auto attempt.
            let binding = self.binding.clone();
            let expected_credential = credential.clone();
            let generated = tokio::task::spawn_blocking(move || {
                let (current, generator) = binding.resolve()?;
                if current != expected_credential {
                    return Err(oxideterm_connections::totp::TotpError::Unavailable);
                }
                Ok(generator.generate(unix_seconds))
            })
            .await;
            let Ok(Ok(code)) = generated else {
                tracker.release_step_if_latest(&credential.id, claimed_step);
                return manual(request).await;
            };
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
        use std::sync::Arc;

        let tracker = Arc::new(TotpReplayTracker::default());
        let start = tokio::time::Instant::now();
        let base = Duration::from_secs(95);
        let clock = move || Ok(base + tokio::time::Instant::now().duration_since(start));

        let generator = TotpGenerator::parse(
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
            TotpParameters::default(),
        )
        .unwrap();

        // First login claims step 3 immediately.
        let (step1, ts1) = claim_fresh_totp_step_with_clock(&tracker, "bastion-1", 30, None, clock)
            .await
            .unwrap();
        assert_eq!((step1, ts1), (3, 90));

        // Unrelated bastion credential claims immediately without waiting.
        let (other_step, _) =
            claim_fresh_totp_step_with_clock(&tracker, "bastion-2", 30, None, clock)
                .await
                .unwrap();
        assert_eq!(other_step, 3);

        // Two concurrent logins for the same bastion wait; cancelling one returns
        // Cancelled immediately without consuming step 4 for the surviving waiter.
        let cancel_cancelled = tokio_util::sync::CancellationToken::new();
        let cancelled_waiter = tokio::spawn({
            let tracker = Arc::clone(&tracker);
            let token = cancel_cancelled.clone();
            async move {
                claim_fresh_totp_step_with_clock(&tracker, "bastion-1", 30, Some(&token), clock)
                    .await
            }
        });
        let surviving_waiter = tokio::spawn({
            let tracker = Arc::clone(&tracker);
            async move { claim_fresh_totp_step_with_clock(&tracker, "bastion-1", 30, None, clock).await }
        });

        tokio::task::yield_now().await;
        cancel_cancelled.cancel();
        assert!(matches!(
            cancelled_waiter.await.unwrap(),
            Err(SshPromptError::Cancelled)
        ));

        let (step2, ts2) = surviving_waiter.await.unwrap().unwrap();
        assert_eq!((step2, ts2), (4, 120));
        assert_ne!(
            generator.generate(ts1).as_str(),
            generator.generate(ts2).as_str()
        );
    }
}
