//! Login actions belong to a saved SSH profile, never to an SSH node or login credential.

use oxideterm_connections::{
    ConnectionStore, LoginActions, LoginStep, PrivilegeResponseMode, SavedConnection,
};
use oxideterm_i18n::I18n;
use oxideterm_terminal::{
    SshSessionConfig,
    login::{Credential, MAX_STEPS, Plan, Reply, Step},
};
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct LoginEditor {
    pub enabled: bool,
    pub timeout: String,
    pub steps: Vec<LoginStep>,
    pub selected: usize,
    pub credentials: Vec<Credential>,
}

fn credentials(connection: &SavedConnection) -> Vec<Credential> {
    connection
        .privilege_credentials
        .iter()
        .filter(|c| {
            c.enabled
                && c.connection_id == connection.id
                && c.response_mode == PrivilegeResponseMode::PasswordOnly
        })
        .map(|c| Credential {
            connection_id: connection.id.clone(),
            id: c.id.clone(),
            label: c.label.clone(),
            revision: format!(
                "{}:{}:{}:{}:{}",
                connection.created_at,
                connection.host,
                connection.port,
                connection.username,
                c.updated_at
            ),
        })
        .collect()
}

pub fn empty_step() -> LoginStep {
    LoginStep {
        enter: true,
        ..Default::default()
    }
}

impl Default for LoginEditor {
    fn default() -> Self {
        Self {
            enabled: false,
            timeout: "30".into(),
            steps: vec![empty_step()],
            selected: 0,
            credentials: Vec::new(),
        }
    }
}

impl LoginEditor {
    pub fn from_saved(saved: &SavedConnection) -> Self {
        let mut editor = Self {
            credentials: credentials(saved),
            ..Default::default()
        };
        if let Some(actions) = &saved.options.login_actions {
            editor.enabled = actions.enabled;
            editor.timeout = actions.timeout_secs.to_string();
            if !actions.steps.is_empty() {
                editor.steps.clone_from(&actions.steps);
            }
        }
        editor
    }

    pub fn current(&self) -> &LoginStep {
        &self.steps[self.selected]
    }
    pub fn current_mut(&mut self) -> &mut LoginStep {
        &mut self.steps[self.selected]
    }

    pub fn save(&self, i18n: &I18n) -> Result<LoginActions, String> {
        // The text field is for menu choices, never a password store. Also
        // validate disabled drafts so toggling off cannot persist a password.
        if self.steps.iter().any(|s| {
            !s.text.is_empty()
                && (s.credential_id.is_some()
                    || oxideterm_terminal::detect_terminal_privilege_prompt(&s.expect).is_some())
        }) {
            return Err(i18n.t("ssh.login_actions.credential_hint"));
        }
        if !self.enabled
            && self.steps.len() == 1
            && self.current().expect.is_empty()
            && self.current().text.is_empty()
        {
            return Ok(LoginActions::default());
        }
        let timeout_secs = self
            .timeout
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=300).contains(n))
            .ok_or_else(|| i18n.t("ssh.login_actions.invalid_timeout"))?;
        let actions = LoginActions {
            enabled: self.enabled,
            timeout_secs,
            steps: self.steps.clone(),
        };
        if actions.enabled {
            compile(&actions, &self.credentials, i18n)?;
        }
        Ok(actions)
    }
}

fn compile(
    actions: &LoginActions,
    credentials: &[Credential],
    i18n: &I18n,
) -> Result<Plan, String> {
    if actions.steps.is_empty()
        || actions.steps.len() > MAX_STEPS
        || !(1..=300).contains(&actions.timeout_secs)
    {
        return Err(i18n.t("ssh.login_actions.failed"));
    }
    let mut steps = std::collections::VecDeque::new();
    for (i, step) in actions.steps.iter().enumerate() {
        let invalid = || {
            i18n.t("ssh.login_actions.invalid")
                .replace("{{step}}", &(i + 1).to_string())
        };
        let reply = match &step.credential_id {
            Some(id) if step.text.is_empty() => Reply::Credential(
                credentials
                    .iter()
                    .find(|c| c.id == *id)
                    .cloned()
                    .ok_or_else(invalid)?,
            ),
            Some(_) => return Err(invalid()),
            None if !step.text.is_empty()
                && oxideterm_terminal::detect_terminal_privilege_prompt(&step.expect).is_some() =>
            {
                return Err(i18n.t("ssh.login_actions.credential_hint"));
            }
            None => Reply::Text(Zeroizing::new(step.text.clone())),
        };
        steps
            .push_back(Step::new(&step.expect, step.regex, reply, step.enter).ok_or_else(invalid)?);
    }
    Ok(Plan {
        steps,
        timeout: std::time::Duration::from_secs(actions.timeout_secs),
        i18n: i18n.clone(),
    })
}

pub fn configure(
    session: SshSessionConfig,
    saved: &SavedConnection,
    i18n: &I18n,
) -> anyhow::Result<SshSessionConfig> {
    let Some(actions) = saved
        .options
        .login_actions
        .as_ref()
        .filter(|actions| actions.enabled)
    else {
        return Ok(session);
    };
    anyhow::ensure!(
        saved.host == session.host()
            && saved.port == session.port()
            && saved.username == session.username(),
        "{}",
        i18n.t("ssh.login_actions.failed")
    );
    let plan = compile(actions, &credentials(saved), i18n).map_err(anyhow::Error::msg)?;
    Ok(session.with_login_actions(plan))
}

pub fn resolve_credential(
    store: &ConnectionStore,
    reference: &Credential,
) -> Option<Zeroizing<String>> {
    let saved = store.get(&reference.connection_id)?;
    let actions = saved.options.login_actions.as_ref()?;
    if !actions.enabled
        || !actions
            .steps
            .iter()
            .any(|s| s.credential_id.as_ref() == Some(&reference.id))
        || !credentials(saved)
            .iter()
            .any(|c| c.id == reference.id && c.revision == reference.revision)
    {
        return None;
    }
    let secret = store
        .get_privilege_credential_secret(&reference.connection_id, &reference.id)
        .ok()?;
    Some(Zeroizing::new(secret.expose_secret().to_owned()))
}
