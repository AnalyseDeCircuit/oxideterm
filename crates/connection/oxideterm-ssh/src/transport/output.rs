struct SshOutputBatcher {
    single: Option<bytes::Bytes>,
    pending: bytes::BytesMut,
    flush_deadline: Option<Instant>,
    interactive_until: Option<Instant>,
}

impl SshOutputBatcher {
    fn new() -> Self {
        Self {
            single: None,
            pending: bytes::BytesMut::new(),
            flush_deadline: None,
            interactive_until: None,
        }
    }

    fn note_interaction(&mut self) {
        self.interactive_until =
            Some(Instant::now() + Duration::from_millis(SSH_OUTPUT_INTERACTIVE_WINDOW_MS));
        self.refresh_deadline();
    }

    fn push(&mut self, bytes: &[u8]) -> bool {
        // Transport bytes can belong to a binary protocol. Text decoders own
        // incomplete characters only after protocol consumers release display data.
        let first = self.single.take();
        let additional = first.as_ref().map_or(0, bytes::Bytes::len) + bytes.len();
        if self.pending.capacity() < additional {
            // Allocate lazily for coalesced packets, not for every idle shell.
            let capacity = if self.pending.is_empty() { additional.max(4096) } else { additional };
            self.pending.reserve(capacity);
        }
        if let Some(first) = first {
            self.pending.extend_from_slice(&first);
        }
        self.pending.extend_from_slice(bytes);
        self.refresh_deadline();
        self.pending.len() >= SSH_OUTPUT_BATCH_MAX_BYTES
    }

    fn is_empty(&self) -> bool {
        self.single.is_none() && self.pending.is_empty()
    }

    // An isolated packet already owns its storage. Copy only when a second
    // packet arrives before its deadline, preserving the pending prefix.
    fn push_channel(&mut self, data: bytes::Bytes, flush: bool) -> Option<bytes::Bytes> {
        if data.is_empty() {
            return if flush { self.take_flush() } else { None };
        }
        if self.is_empty() {
            if flush || data.len() >= SSH_OUTPUT_BATCH_MAX_BYTES {
                return Some(data);
            }
            self.single = Some(data);
            self.refresh_deadline();
            return None;
        }
        if self.push(&data) || flush { self.take_flush() } else { None }
    }

    fn flush_due(&self) -> Option<Instant> {
        self.flush_deadline
    }

    fn take_flush(&mut self) -> Option<bytes::Bytes> {
        self.flush_deadline = None;
        self.single.take().or_else(|| {
            (!self.pending.is_empty()).then(|| self.pending.split().freeze())
        })
    }

    fn refresh_deadline(&mut self) {
        if self.is_empty() {
            self.flush_deadline = None;
            return;
        }

        let now = Instant::now();
        let interactive = self
            .interactive_until
            .is_some_and(|deadline| deadline > now);
        let delay = if interactive {
            SSH_OUTPUT_INTERACTIVE_FLUSH_MS
        } else {
            SSH_OUTPUT_FLUSH_MS
        };
        // More output must not postpone bytes already waiting for the consumer.
        let deadline = now + Duration::from_millis(delay);
        self.flush_deadline = Some(
            self.flush_deadline
                .map_or(deadline, |current| current.min(deadline)),
        );
    }
}

#[derive(Clone)]
struct SshSftpChannelOpener {
    // A cached session belongs to the registry entry and must not retain that entry in turn.
    transport: Arc<PooledSshConnection>,
}

impl SshConnectionHandle {
    pub(crate) async fn create_sftp_session(
        &self,
    ) -> Result<oxideterm_sftp::SftpSession, SftpError> {
        let transport = self.physical::<PooledSshConnection>().ok_or_else(|| {
            SftpError::ChannelError("no active SSH connection is available for SFTP".into())
        })?;
        let opener = SshSftpChannelOpener { transport };
        oxideterm_sftp::SftpSession::new(opener, self.connection_id().to_string()).await
    }
}

impl SftpChannelOpener for SshSftpChannelOpener {
    fn transfer_windows(&self) -> oxideterm_sftp::SftpTransferWindows {
        self.transport
            .sftp_windows
            .get_or_init(Default::default)
            .clone()
    }

    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.transport.audit.clone()
    }

    fn open_sftp_channel(
        &self,
    ) -> impl Future<Output = Result<russh::Channel<client::Msg>, SftpError>> + Send {
        async {
            // Auxiliary channels belong to this SFTP session's transport, never a later registry binding.
            self.transport
                .target
                .channel_open_session()
                .await
                .map_err(|error| match error {
                    russh::Error::ChannelOpenFailure(
                        russh::ChannelOpenFailure::ConnectFailed
                        | russh::ChannelOpenFailure::ResourceShortage,
                    ) => SftpError::ChannelOpenRejected(error.to_string()),
                    _ => SftpError::ChannelError(error.to_string()),
                })
        }
    }
}

impl SftpExecChannelOpener for SshConnectionHandle {
    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.physical::<PooledSshConnection>()
            .and_then(|transport| transport.audit.clone())
    }

    fn open_exec_channel(
        &self,
    ) -> impl Future<Output = Result<russh::Channel<client::Msg>, SftpError>> + Send {
        async {
            self.open_session_channel()
                .await
                .map_err(|error| SftpError::ChannelError(error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_batcher_preserves_text_and_binary_protocol_bytes_across_chunks() {
        let mut batcher = SshOutputBatcher::new();
        let data = bytes::Bytes::from(vec![0xfe; SSH_OUTPUT_BATCH_MAX_BYTES]);
        let direct = batcher.push_channel(data.clone(), false).unwrap();
        assert_eq!(direct.as_ptr(), data.as_ptr());
        let small = bytes::Bytes::from_static(b"echo");
        assert!(batcher.push_channel(small.clone(), false).is_none());
        assert_eq!(batcher.take_flush().unwrap().as_ptr(), small.as_ptr());
        assert!(batcher.push_channel(small.clone(), false).is_none());
        let held = batcher.push_channel(bytes::Bytes::from_static(b" one"), true).unwrap();
        assert!(batcher.push_channel(small, false).is_none());
        let next = batcher.push_channel(bytes::Bytes::from_static(b" two"), true).unwrap();
        assert_eq!(&held[..], b"echo one");
        assert_eq!(&next[..], b"echo two");
        assert!(batcher.push_channel(bytes::Bytes::from_static(b"head"), false).is_none());
        let joined = batcher.push_channel(data.clone(), false).unwrap();
        assert_eq!(&joined[..4], b"head");
        assert_eq!(&joined[4..], &data[..]);
        let fixtures: &[&[u8]] = &[
            "ASCII 中文 e\u{301} 🦀\r\n".as_bytes(),
            b"\x1b[31mred\x1b[0m\r\n::TRZSZ:TRANSFER:S:1.1.0:12345678\r\n",
            b"**\x18B00000000000000\r\n\x11\x00\xff\x80\xe4\xbd",
        ];
        for fixture in fixtures {
            for chunk_size in 1..=fixture.len() {
                for flush_each_chunk in [false, true] {
                    let mut batcher = SshOutputBatcher::new();
                    let mut received = Vec::new();
                    for chunk in fixture.chunks(chunk_size) {
                        let full = batcher.push(chunk);
                        if (full || flush_each_chunk)
                            && let Some(bytes) = batcher.take_flush()
                        {
                            received.extend(bytes);
                        }
                    }
                    if let Some(bytes) = batcher.take_flush() {
                        received.extend(bytes);
                    }
                    assert_eq!(
                        received, *fixture,
                        "chunk size {chunk_size}, flush each chunk {flush_each_chunk}"
                    );
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn output_batcher_flush_deadline_is_not_postponed_by_more_output() {
        let mut batcher = SshOutputBatcher::new();
        batcher.push(b"first");
        let deadline = batcher.flush_due().unwrap();
        tokio::time::sleep(Duration::from_millis(2)).await;
        batcher.push(b" second");
        tokio::time::sleep_until(deadline).await;
        assert!(batcher.flush_due().unwrap() <= Instant::now());
        assert_eq!(
            batcher.take_flush().as_deref(),
            Some(b"first second".as_slice())
        );

        batcher.push(b"third");
        let normal_deadline = batcher.flush_due().unwrap();
        batcher.note_interaction();
        let interactive_deadline = batcher.flush_due().unwrap();
        assert!(interactive_deadline < normal_deadline);
        tokio::time::sleep(Duration::from_micros(500)).await;
        batcher.note_interaction();
        batcher.push(b" fourth");
        tokio::time::sleep_until(interactive_deadline).await;
        assert!(batcher.flush_due().unwrap() <= Instant::now());
        assert_eq!(
            batcher.take_flush().as_deref(),
            Some(b"third fourth".as_slice())
        );
    }

    #[tokio::test]
    async fn ssh_output_channel_releases_byte_capacity_after_consumption() {
        let (sender, mut receiver) = ssh_output_channel();
        let chunk = vec![b'x'; SSH_OUTPUT_BATCH_MAX_BYTES];
        for _ in 0..(SSH_OUTPUT_BACKLOG_BYTES / SSH_OUTPUT_BATCH_MAX_BYTES) {
            sender.send(chunk.clone()).await.unwrap();
        }

        let blocked_sender = sender.clone();
        let blocked_chunk = chunk.clone();
        let mut blocked = tokio::spawn(async move { blocked_sender.send(blocked_chunk).await });
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut blocked)
                .await
                .is_err()
        );

        drop(receiver.try_recv().unwrap());
        tokio::time::timeout(Duration::from_secs(1), blocked)
            .await
            .expect("released bytes should wake the producer")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn output_cancellation_wakes_both_byte_and_message_capacity_waiters() {
        for chunk_size in [1, SSH_OUTPUT_BATCH_MAX_BYTES] {
            let (sender, receiver) = ssh_output_channel();
            let count = SSH_OUTPUT_CHANNEL_CAPACITY.min(SSH_OUTPUT_BACKLOG_BYTES / chunk_size);
            for _ in 0..count {
                sender.send(vec![b'x'; chunk_size]).await.unwrap();
            }
            let pending_sender = sender.clone();
            let mut pending =
                tokio::spawn(async move { pending_sender.send(b"blocked".to_vec()).await });
            assert!(
                tokio::time::timeout(Duration::from_millis(10), &mut pending)
                    .await
                    .is_err()
            );
            receiver.cancellation_handle().cancel();
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(1), pending)
                    .await
                    .unwrap()
                    .unwrap(),
                Err(b"blocked".to_vec())
            );
            let (other, mut other_rx) = ssh_output_channel();
            other.send(b"independent".to_vec()).await.unwrap();
            assert_eq!(&*other_rx.try_recv().unwrap(), b"independent");
        }
    }

    #[tokio::test]
    async fn output_receiver_drop_wakes_sender_while_a_chunk_is_retained() {
        let (sender, mut receiver) = ssh_output_channel();
        sender
            .send(vec![b'x'; SSH_OUTPUT_BACKLOG_BYTES])
            .await
            .unwrap();
        let retained = receiver.try_recv().unwrap();
        let mut blocked = tokio::spawn(async move { sender.send(b"next".to_vec()).await });
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut blocked)
                .await
                .is_err()
        );
        drop(receiver);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), blocked)
                .await
                .unwrap()
                .unwrap(),
            Err(b"next".to_vec())
        );
        assert_eq!(&retained[..4], b"xxxx");
    }

    #[tokio::test]
    async fn output_boundary_excludes_later_packets_and_keeps_received_capacity() {
        let (sender, mut receiver) = ssh_output_channel();
        sender.send(b"first".to_vec()).await.unwrap();
        let boundary = receiver.published_sequence();
        sender.send(b"later".to_vec()).await.unwrap();
        let first = receiver.try_recv().unwrap();
        let later = receiver.try_recv().unwrap();
        assert_eq!((first.sequence(), &*first), (boundary, b"first".as_slice()));
        assert_eq!(
            (later.sequence(), &*later),
            (boundary + 1, b"later".as_slice())
        );
        assert_eq!(
            sender.byte_permits.available_permits(),
            SSH_OUTPUT_BACKLOG_BYTES - 10
        );
        drop(first);
        assert_eq!(
            sender.byte_permits.available_permits(),
            SSH_OUTPUT_BACKLOG_BYTES - 5
        );
    }

    #[test]
    fn ssh_client_config_enables_legacy_algorithms_only_when_requested() {
        let preferences = oxideterm_connections::SshAlgorithmPreferences::default();
        let modern = ssh_client_config(false, &preferences).unwrap();
        let legacy = ssh_client_config(true, &preferences).unwrap();

        assert!(!modern.preferred.kex.contains(&russh::kex::DH_G14_SHA1));
        assert!(legacy.preferred.kex.contains(&russh::kex::DH_G14_SHA1));
        assert!(
            !modern
                .preferred
                .cipher
                .contains(&russh::cipher::TRIPLE_DES_CBC)
        );
        assert!(
            legacy
                .preferred
                .cipher
                .contains(&russh::cipher::TRIPLE_DES_CBC)
        );
        assert_eq!(modern.window_size, 32 * 1024 * 1024);
        assert_eq!(modern.maximum_packet_size, 256 * 1024);
        assert_eq!(legacy.window_size, 2 * 1024 * 1024);
        assert_eq!(legacy.maximum_packet_size, 32 * 1024);
        assert_eq!(modern.gex.min_group_size(), 3072);
        assert_eq!(modern.gex.preferred_group_size(), 8192);
        assert_eq!(legacy.gex.min_group_size(), 2048);
        assert_eq!(legacy.gex.preferred_group_size(), 2048);
        let explicit = ssh_client_config(
            false,
            &oxideterm_connections::SshAlgorithmPreferences {
                kex: vec!["diffie-hellman-group-exchange-sha1".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(explicit.gex.min_group_size(), 2048);
        assert_eq!(explicit.gex.max_group_size(), 8192);
        let explicit_sha256 = ssh_client_config(
            false,
            &oxideterm_connections::SshAlgorithmPreferences {
                kex: vec!["diffie-hellman-group-exchange-sha256".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(explicit_sha256.gex.min_group_size(), 2048);
        assert_eq!(explicit_sha256.gex.preferred_group_size(), 3072);
        assert_eq!(explicit_sha256.gex.max_group_size(), 8192);
        let custom_keepalive =
            ssh_client_config_with_keepalive(false, &preferences, 45, 5, false).unwrap();
        assert_eq!(
            custom_keepalive.keepalive_interval,
            Some(Duration::from_secs(45))
        );
        assert_eq!(custom_keepalive.keepalive_max, 5);
        let single_channel =
            ssh_client_config_with_keepalive(false, &preferences, 45, 5, true).unwrap();
        assert_eq!(single_channel.keepalive_interval, None);
        assert_eq!(
            auth_algorithm_attempt_order(true, None, false),
            vec![Some(HashAlg::Sha512), Some(HashAlg::Sha256), None]
        );
        assert_eq!(
            auth_algorithm_attempt_order(true, None, true),
            vec![None, Some(HashAlg::Sha256), Some(HashAlg::Sha512)]
        );
        assert_eq!(
            auth_algorithm_attempt_order(true, Some(Some(HashAlg::Sha256)), true),
            vec![Some(HashAlg::Sha256), Some(HashAlg::Sha512), None]
        );
    }
}
