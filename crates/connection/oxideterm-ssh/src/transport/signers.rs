type NativeAgentClient = AgentClient<Box<dyn AgentStream + Send + Unpin + 'static>>;

// russh awaits the signer inside its authentication future. Waiting for a touch,
// PIN, or agent approval must not consume the deadline for the next peer reply.
struct InteractiveSigner<S> {
    inner: S,
    signing: tokio::sync::watch::Sender<bool>,
}

impl<S: RusshSigner + Send> RusshSigner for InteractiveSigner<S> {
    type Error = S::Error;

    async fn auth_sign(
        &mut self,
        key: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> Result<Vec<u8>, Self::Error> {
        self.signing.send_replace(true);
        let result = self.inner.auth_sign(key, hash_alg, to_sign).await;
        self.signing.send_replace(false);
        result
    }
}

enum SignedAuthError<E> {
    Timeout,
    Signer(E),
}

impl From<SignedAuthError<LocalSignerError>> for SshTransportError {
    fn from(error: SignedAuthError<LocalSignerError>) -> Self {
        match error {
            SignedAuthError::Timeout => Self::Timeout,
            SignedAuthError::Signer(error) => Self::AuthenticationFailed(error.to_string()),
        }
    }
}

async fn authenticate_with_interactive_signer<S: RusshSigner + Send>(
    handle: &mut client::Handle<NativeClientHandler>,
    username: &str,
    identity: AgentIdentity,
    hash_alg: Option<HashAlg>,
    signer: S,
) -> Result<client::AuthResult, SignedAuthError<S::Error>> {
    let (signing, mut state) = tokio::sync::watch::channel(false);
    let mut signer = InteractiveSigner {
        inner: signer,
        signing,
    };
    let request = async {
        match identity {
            AgentIdentity::PublicKey { key, .. } => {
                handle
                    .authenticate_publickey_with(username, key, hash_alg, &mut signer)
                    .await
            }
            AgentIdentity::Certificate { certificate, .. } => {
                handle
                    .authenticate_certificate_with(username, certificate, hash_alg, &mut signer)
                    .await
            }
        }
    };
    tokio::pin!(request);
    loop {
        let waiting_for_peer = !*state.borrow_and_update();
        tokio::select! {
            biased;
            result = &mut request => return result.map_err(SignedAuthError::Signer),
            _ = state.changed() => {}
            _ = tokio::time::sleep(AUTH_NETWORK_TIMEOUT), if waiting_for_peer => {
                return Err(SignedAuthError::Timeout);
            }
        }
    }
}

#[derive(Debug)]
enum AgentSignerError {
    Send(russh::SendError),
    EndpointUnavailable,
    SignFailed(russh::keys::Error),
}

impl From<russh::SendError> for AgentSignerError {
    fn from(error: russh::SendError) -> Self {
        Self::Send(error)
    }
}

/// Send-safe wrapper around russh's agent client.
///
/// Tauri keeps the same wrapper because russh's blanket `Signer` impl for
/// `AgentClient` can produce a future whose borrowed `AgentIdentity` lifetime
/// is not general enough once the SSH connect flow is spawned onto a Send
/// runtime. Native terminal startup has the same Send boundary, so keep the
/// owned-key clone here instead of passing `AgentClient` directly.
///
/// Open a fresh agent connection for each signing request instead of reusing
/// the identity-listing stream across keys: some SSH agents close the stream
/// after listing identities, refusing a sign request, or completing one
/// exchange, which would otherwise fail every subsequent identity locally on
/// the closed socket.
struct AgentSigner<'a> {
    endpoint: &'a SshAgentEndpoint,
}

impl RusshSigner for AgentSigner<'_> {
    type Error = AgentSignerError;

    fn auth_sign(
        &mut self,
        key: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> impl std::future::Future<Output = Result<Vec<u8>, Self::Error>> + Send {
        let endpoint = self.endpoint.clone();
        let key_owned = key.clone();
        async move {
            let mut agent = connect_agent_endpoint(&endpoint)
                .await
                .map_err(|_| AgentSignerError::EndpointUnavailable)?;
            agent
                .sign_request(&key_owned, hash_alg, to_sign)
                .await
                .map_err(AgentSignerError::SignFailed)
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum LocalSignerError {
    #[error(transparent)]
    Send(#[from] russh::SendError),
    #[error("{0}")]
    Sign(String),
}

struct LocalKeySigner {
    key: Arc<PrivateKey>,
}

impl LocalKeySigner {
    fn new(key: Arc<PrivateKey>) -> Self {
        Self { key }
    }
}

impl RusshSigner for LocalKeySigner {
    type Error = LocalSignerError;

    fn auth_sign(
        &mut self,
        _key: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send {
        let key = Arc::clone(&self.key);
        async move { sign_auth_payload_with_hash_alg(key.as_ref(), hash_alg, to_sign) }
    }
}
