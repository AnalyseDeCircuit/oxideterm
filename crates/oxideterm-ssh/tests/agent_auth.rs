#[cfg(unix)]
mod unix_agent_auth {
    use std::{
        collections::HashSet,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use oxideterm_ssh::{AuthMethod, SshConfig, SshTransportClient};
    use russh::{
        MethodKind, MethodSet,
        keys::{
            Algorithm, HashAlg, PrivateKey, PublicKeyBase64, signature::Signer,
            ssh_key::private::KeypairData,
        },
        server,
    };
    use ssh_encoding::{Decode, Decoder, Encode};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, UnixListener, UnixStream},
    };

    const SSH_AGENT_FAILURE: u8 = 5;
    const SSH2_AGENTC_REQUEST_IDENTITIES: u8 = 11;
    const SSH2_AGENT_IDENTITIES_ANSWER: u8 = 12;
    const SSH2_AGENTC_SIGN_REQUEST: u8 = 13;
    const SSH2_AGENT_SIGN_RESPONSE: u8 = 14;
    const RSA_SHA2_256_FLAG: u32 = 2;
    const RSA_SHA2_512_FLAG: u32 = 4;

    #[derive(Clone, Copy)]
    enum SignBehavior {
        Sign,
        SignThenClose,
        RefuseKeepOpen,
        RefuseThenClose,
        CloseWithoutReply,
    }

    struct MockAgent {
        socket_path: PathBuf,
        sign_requests: Arc<Mutex<Vec<String>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockAgent {
        fn drop(&mut self) {
            self.task.abort();
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }

    fn short_socket_path() -> PathBuf {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let file_name = format!("ot-ag-{}-{id}.sock", std::process::id());
        let candidate = std::env::temp_dir().join(&file_name);
        if candidate.as_os_str().len() < 96 {
            candidate
        } else {
            PathBuf::from("/tmp").join(file_name)
        }
    }

    async fn write_agent_frame(stream: &mut UnixStream, body: &[u8]) -> std::io::Result<()> {
        let len = u32::try_from(body.len()).expect("frame length fits u32");
        stream.write_all(&len.to_be_bytes()).await?;
        stream.write_all(body).await?;
        stream.flush().await
    }

    fn encode_identities_answer(keys: &[(PrivateKey, SignBehavior)]) -> Vec<u8> {
        let mut body = vec![SSH2_AGENT_IDENTITIES_ANSWER];
        (u32::try_from(keys.len()).expect("identity count fits u32"))
            .encode(&mut body)
            .unwrap();
        for (idx, (key, _)) in keys.iter().enumerate() {
            let blob = key.public_key().to_bytes().unwrap();
            blob.as_slice().encode(&mut body).unwrap();
            format!("key-{idx}").encode(&mut body).unwrap();
        }
        body
    }

    fn encode_sign_response(key: &PrivateKey, data: &[u8], flags: u32) -> Vec<u8> {
        let hash_alg = match flags {
            RSA_SHA2_256_FLAG => Some(HashAlg::Sha256),
            RSA_SHA2_512_FLAG => Some(HashAlg::Sha512),
            _ => None,
        };
        let signature = match key.key_data() {
            KeypairData::Rsa(rsa_key) => Signer::try_sign(&(rsa_key, hash_alg), data).unwrap(),
            keypair => Signer::try_sign(keypair, data).unwrap(),
        };
        let mut sig_blob = Vec::new();
        signature.encode(&mut sig_blob).unwrap();
        let mut body = vec![SSH2_AGENT_SIGN_RESPONSE];
        sig_blob.as_slice().encode(&mut body).unwrap();
        body
    }

    async fn serve_agent_connection(
        mut stream: UnixStream,
        keys: Arc<Vec<(PrivateKey, SignBehavior)>>,
        close_after_list: bool,
        sign_requests: Arc<Mutex<Vec<String>>>,
    ) {
        loop {
            let mut len_buf = [0u8; 4];
            if stream.read_exact(&mut len_buf).await.is_err() {
                break;
            }
            let len = u32::from_be_bytes(len_buf) as usize;
            let mut msg = vec![0u8; len];
            if stream.read_exact(&mut msg).await.is_err() {
                break;
            }
            match msg.first().copied() {
                Some(SSH2_AGENTC_REQUEST_IDENTITIES) => {
                    let body = encode_identities_answer(&keys);
                    if write_agent_frame(&mut stream, &body).await.is_err() || close_after_list {
                        let _ = stream.shutdown().await;
                        break;
                    }
                }
                Some(SSH2_AGENTC_SIGN_REQUEST) => {
                    let mut dec = Decoder::new(&msg[1..]).unwrap();
                    let blob = Vec::<u8>::decode(&mut dec).unwrap();
                    let data = Vec::<u8>::decode(&mut dec).unwrap();
                    let flags = u32::decode(&mut dec).unwrap();
                    let Some((key, behavior)) = keys
                        .iter()
                        .find(|(candidate, _)| candidate.public_key().to_bytes().unwrap() == blob)
                    else {
                        let _ = write_agent_frame(&mut stream, &[SSH_AGENT_FAILURE]).await;
                        continue;
                    };
                    sign_requests
                        .lock()
                        .unwrap()
                        .push(key.public_key().public_key_base64());
                    match behavior {
                        SignBehavior::Sign => {
                            let body = encode_sign_response(key, &data, flags);
                            if write_agent_frame(&mut stream, &body).await.is_err() {
                                break;
                            }
                        }
                        SignBehavior::SignThenClose => {
                            let body = encode_sign_response(key, &data, flags);
                            let _ = write_agent_frame(&mut stream, &body).await;
                            let _ = stream.shutdown().await;
                            break;
                        }
                        SignBehavior::RefuseKeepOpen => {
                            if write_agent_frame(&mut stream, &[SSH_AGENT_FAILURE])
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        SignBehavior::RefuseThenClose => {
                            let _ = write_agent_frame(&mut stream, &[SSH_AGENT_FAILURE]).await;
                            let _ = stream.shutdown().await;
                            break;
                        }
                        SignBehavior::CloseWithoutReply => {
                            let _ = stream.shutdown().await;
                            break;
                        }
                    }
                }
                _ => {
                    let _ = write_agent_frame(&mut stream, &[SSH_AGENT_FAILURE]).await;
                }
            }
        }
    }

    async fn start_mock_agent(
        keys: Vec<(PrivateKey, SignBehavior)>,
        close_after_list: bool,
    ) -> MockAgent {
        let socket_path = short_socket_path();
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).expect("bind mock agent socket");
        let keys = Arc::new(keys);
        let sign_requests = Arc::new(Mutex::new(Vec::new()));
        let log = sign_requests.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(serve_agent_connection(
                    stream,
                    keys.clone(),
                    close_after_list,
                    log.clone(),
                ));
            }
        });
        MockAgent {
            socket_path,
            sign_requests,
            task,
        }
    }

    struct PubkeyPeer {
        probe_accepted: Option<HashSet<String>>,
        sign_accepted: HashSet<String>,
        offered_keys: Arc<Mutex<Vec<String>>>,
        authenticated_keys: Arc<Mutex<Vec<String>>>,
    }

    impl server::Handler for PubkeyPeer {
        type Error = russh::Error;

        async fn auth_publickey_offered(
            &mut self,
            _user: &str,
            public_key: server::PublicKeyOffer<'_>,
        ) -> Result<server::Auth, Self::Error> {
            let b64 = public_key.public_key.public_key_base64();
            self.offered_keys.lock().unwrap().push(b64.clone());
            let allow_probe = self
                .probe_accepted
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&b64));
            if allow_probe {
                Ok(server::Auth::Accept)
            } else {
                Ok(server::Auth::Reject {
                    proceed_with_methods: Some(MethodSet::from([MethodKind::PublicKey].as_slice())),
                    partial_success: false,
                })
            }
        }

        async fn auth_publickey(
            &mut self,
            _user: &str,
            public_key: server::VerifiedPublicKey<'_>,
        ) -> Result<server::Auth, Self::Error> {
            let b64 = public_key.public_key.public_key_base64();
            if self.sign_accepted.contains(&b64) {
                self.authenticated_keys.lock().unwrap().push(b64);
                Ok(server::Auth::Accept)
            } else {
                Ok(server::Auth::Reject {
                    proceed_with_methods: Some(MethodSet::from([MethodKind::PublicKey].as_slice())),
                    partial_success: false,
                })
            }
        }
    }

    struct MockServer {
        port: u16,
        fingerprint: String,
        offered_keys: Arc<Mutex<Vec<String>>>,
        authenticated_keys: Arc<Mutex<Vec<String>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn start_pubkey_server(
        probe_accepted: Option<HashSet<String>>,
        sign_accepted: HashSet<String>,
    ) -> MockServer {
        let host_key = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let mut config = server::Config::default();
        config.auth_rejection_time = Duration::ZERO;
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        config.keys.push(host_key);
        let config = Arc::new(config);
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let offered_keys = Arc::new(Mutex::new(Vec::new()));
        let authenticated_keys = Arc::new(Mutex::new(Vec::new()));
        let offered_clone = offered_keys.clone();
        let auth_clone = authenticated_keys.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = PubkeyPeer {
                    probe_accepted: probe_accepted.clone(),
                    sign_accepted: sign_accepted.clone(),
                    offered_keys: offered_clone.clone(),
                    authenticated_keys: auth_clone.clone(),
                };
                let cfg = config.clone();
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(cfg, stream, handler).await {
                        let _ = session.await;
                    }
                });
            }
        });
        MockServer {
            port,
            fingerprint,
            offered_keys,
            authenticated_keys,
            task,
        }
    }

    fn agent_config(port: u16, fingerprint: String, socket: &Path) -> SshConfig {
        let mut config = SshConfig::password("127.0.0.1", port, "agent-user", "");
        config.auth = AuthMethod::Agent;
        config.identity_agent = Some(socket.display().to_string());
        config.trust_host_key = Some(false);
        config.expected_host_key_fingerprint = Some(fingerprint);
        config.strict_host_key_checking = true;
        config.timeout_secs = 5;
        config
    }

    #[tokio::test]
    async fn agent_auth_continues_to_later_keys_when_agent_closes_stream_between_requests() {
        let first_key = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
        let second_key = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
        let first_b64 = first_key.public_key().public_key_base64();
        let second_b64 = second_key.public_key().public_key_base64();

        // Each case disconnects the agent stream after the first exchange; the
        // client must open a fresh agent connection for the next identity
        // instead of failing every subsequent key on the closed socket.
        for (label, first_behavior) in [
            ("refuse_then_close", SignBehavior::RefuseThenClose),
            ("close_without_reply", SignBehavior::CloseWithoutReply),
            ("sign_then_close", SignBehavior::SignThenClose),
        ] {
            let agent = start_mock_agent(
                vec![
                    (first_key.clone(), first_behavior),
                    (second_key.clone(), SignBehavior::Sign),
                ],
                false,
            )
            .await;
            let server = start_pubkey_server(None, HashSet::from([second_b64.clone()])).await;

            SshTransportClient::new(agent_config(
                server.port,
                server.fingerprint.clone(),
                &agent.socket_path,
            ))
            .test_connection()
            .await
            .unwrap_or_else(|error| panic!("{label}: expected second key to succeed: {error}"));

            assert_eq!(
                *agent.sign_requests.lock().unwrap(),
                vec![first_b64.clone(), second_b64.clone()],
                "{label}: first key must not be retried and second key must reach agent"
            );
            assert_eq!(
                *server.authenticated_keys.lock().unwrap(),
                vec![second_b64.clone()],
                "{label}: server must authenticate the second key"
            );
        }

        // Also cover agents that close the stream immediately after listing identities.
        let agent = start_mock_agent(
            vec![
                (first_key.clone(), SignBehavior::Sign),
                (second_key.clone(), SignBehavior::Sign),
            ],
            true,
        )
        .await;
        let server = start_pubkey_server(
            Some(HashSet::from([second_b64.clone()])),
            HashSet::from([second_b64.clone()]),
        )
        .await;

        SshTransportClient::new(agent_config(
            server.port,
            server.fingerprint.clone(),
            &agent.socket_path,
        ))
        .test_connection()
        .await
        .expect("agent closing stream after listing identities must still sign matching key");

        assert_eq!(
            *server.offered_keys.lock().unwrap(),
            vec![first_b64, second_b64.clone()]
        );
        assert_eq!(
            *agent.sign_requests.lock().unwrap(),
            vec![second_b64.clone()]
        );
        assert_eq!(*server.authenticated_keys.lock().unwrap(), vec![second_b64]);
    }

    #[tokio::test]
    async fn agent_auth_skips_probe_rejected_keys_and_signs_matching_later_key() {
        let rsa_key =
            PrivateKey::random(&mut rand10::rng(), Algorithm::Rsa { hash: None }).unwrap();
        let refused_key = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
        let accepted_key = PrivateKey::random(&mut rand10::rng(), Algorithm::Ed25519).unwrap();
        let rsa_b64 = rsa_key.public_key().public_key_base64();
        let refused_b64 = refused_key.public_key().public_key_base64();
        let accepted_b64 = accepted_key.public_key().public_key_base64();

        let agent = start_mock_agent(
            vec![
                (rsa_key, SignBehavior::Sign),
                (refused_key, SignBehavior::RefuseKeepOpen),
                (accepted_key, SignBehavior::Sign),
            ],
            false,
        )
        .await;
        let server = start_pubkey_server(
            Some(HashSet::from([refused_b64.clone(), accepted_b64.clone()])),
            HashSet::from([accepted_b64.clone()]),
        )
        .await;

        SshTransportClient::new(agent_config(
            server.port,
            server.fingerprint.clone(),
            &agent.socket_path,
        ))
        .test_connection()
        .await
        .expect("later accepted key must succeed after probe rejection and agent refusal");

        // All identities are offered in the first pass before any RSA hash retries.
        assert_eq!(
            *server.offered_keys.lock().unwrap(),
            vec![rsa_b64, refused_b64.clone(), accepted_b64.clone()]
        );
        // Only keys that received PK_OK from the server may trigger agent sign prompts.
        assert_eq!(
            *agent.sign_requests.lock().unwrap(),
            vec![refused_b64, accepted_b64.clone()]
        );
        assert_eq!(
            *server.authenticated_keys.lock().unwrap(),
            vec![accepted_b64]
        );
    }
}
