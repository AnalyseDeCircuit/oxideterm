//! Login actions belong to a saved SSH profile, never to an SSH node or login credential.

use crate::form_state::{
    ConnectionFormDrawer, NewConnectionField, NewConnectionForm, NewConnectionTransport,
    clear_connection_selection,
};
use oxideterm_connections::{ConnectionStore, LoginActions, LoginStep, SavedConnection};
use oxideterm_i18n::I18n;
use oxideterm_session_adapter::login::{LoginError, compile_steps, credentials};
use oxideterm_terminal::{
    SshSessionConfig,
    login::{Credential, Plan},
};
use oxideterm_terminal_triggers::LoginPattern;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct LoginEditor {
    pub enabled: bool,
    pub timeout: String,
    pub steps: Vec<LoginDraft>,
    pub variable_menu: bool,
    pub selected: usize,
    pub credentials: Vec<Credential>,
}

#[derive(Clone, PartialEq)]
pub struct LoginDraft {
    // An edit or reorder keeps the original step; adding a replacement does not.
    pub(crate) batch_original: bool,
    // The mapping travels with the step on reordering, never with its list index.
    pub(crate) batch_credentials: std::collections::BTreeMap<String, String>,
    step: LoginStep,
    original_literal: Option<std::sync::Arc<Zeroizing<String>>>,
    pub lookback: String,
    pub history: oxideterm_terminal_triggers::PreviousMatch,
    pub check_history: bool,
}

impl From<LoginStep> for LoginDraft {
    fn from(mut step: LoginStep) -> Self {
        let check_history = step.previous.is_some();
        let history = step.previous.take().unwrap_or_default();
        Self {
            // Editing the host or reordering steps must not reinterpret a saved literal reply.
            original_literal: (!step.template && LoginPattern::has_variables(&step.text))
                .then(|| std::sync::Arc::new(Zeroizing::new(step.text.clone()))),
            batch_original: false,
            batch_credentials: Default::default(),
            lookback: history.lines.to_string(),
            history,
            check_history,
            step,
        }
    }
}
impl std::ops::Deref for LoginDraft {
    type Target = LoginStep;
    fn deref(&self) -> &LoginStep {
        &self.step
    }
}
impl std::ops::DerefMut for LoginDraft {
    fn deref_mut(&mut self) -> &mut LoginStep {
        &mut self.step
    }
}
pub fn empty_step() -> LoginDraft {
    LoginStep {
        enter: true,
        ..Default::default()
    }
    .into()
}

impl Default for LoginEditor {
    fn default() -> Self {
        Self {
            enabled: false,
            timeout: "30".into(),
            steps: vec![empty_step()],
            selected: 0,
            variable_menu: false,
            credentials: Vec::new(),
        }
    }
}

impl NewConnectionForm {
    pub(crate) fn login_actions_open(&self) -> bool {
        self.transport == NewConnectionTransport::Ssh
            && self.active_drawer == Some(ConnectionFormDrawer::LoginActions)
    }

    pub(crate) fn blur_login_input(&mut self) {
        self.login_editor.variable_menu = false;
        self.field_focused = false;
        // Returning to the main form must not reactivate an invisible step on Tab.
        self.focused_field = NewConnectionField::Name;
        clear_connection_selection(self);
    }

    pub(crate) fn toggle_login_variables(&mut self) {
        let open = !self.login_editor.variable_menu;
        if !self.field_focused || self.focused_field != NewConnectionField::LoginText {
            self.blur_login_input();
        }
        self.login_editor.variable_menu = open;
    }

    pub(crate) fn cycle_login_input(&mut self, forward: bool) {
        use NewConnectionField::*;
        let current = self.field_focused.then_some(self.focused_field);
        self.blur_login_input();
        if !self.login_editor.enabled {
            return;
        }
        let mut fields = vec![LoginTimeout, LoginExpect];
        let step = self.login_editor.current();
        if step.check_history {
            fields.extend([LoginPreviousLines, LoginPreviousPattern]);
        }
        if step.credential_id.is_none() {
            fields.push(LoginText);
        }
        if let Some(next) =
            oxideterm_gpui_ui::confirm::FocusCycle::new(&fields).next(current, forward)
        {
            self.focused_field = next;
            self.field_focused = true;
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
                editor.steps = actions
                    .steps
                    .iter()
                    .cloned()
                    .map(LoginDraft::from)
                    .collect();
            }
        }
        editor
    }

    pub fn current(&self) -> &LoginDraft {
        &self.steps[self.selected]
    }
    pub fn current_mut(&mut self) -> &mut LoginDraft {
        &mut self.steps[self.selected]
    }

    pub(crate) fn is_empty_draft(&self) -> bool {
        !self.enabled
            && self.steps.len() == 1
            && !self.current().check_history
            && self.current().expect.is_empty()
            && self.current().text.is_empty()
    }

    pub fn save(&self, i18n: &I18n) -> Result<(LoginActions, Option<String>), String> {
        // The text field is for menu choices, never a password store. Also
        // validate disabled drafts so toggling off cannot persist a password.
        if self.steps.iter().any(|s| {
            !s.text.is_empty()
                && (s.credential_id.is_some()
                    || oxideterm_terminal::detect_terminal_privilege_prompt(&s.expect).is_some())
        }) {
            return Err(i18n.t("ssh.login_actions.credential_hint"));
        }
        if self.is_empty_draft() {
            return Ok((LoginActions::default(), None));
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
            steps: self
                .steps
                .iter()
                .map(|draft| {
                    let mut step = draft.step.clone();
                    step.template = step.credential_id.is_none()
                        && LoginPattern::has_variables(&step.text)
                        && !draft
                            .original_literal
                            .as_ref()
                            .is_some_and(|s| s.as_str() == step.text);
                    if draft.check_history {
                        let mut previous = draft.history.clone();
                        previous.lines = draft.lookback.parse().unwrap_or_default();
                        step.previous = Some(previous);
                    }
                    step
                })
                .collect(),
        };
        let mut warning = None;
        if actions.enabled
            || actions
                .steps
                .iter()
                .any(|s| s.template || s.previous.is_some())
        {
            let plan = compile(&actions, &self.credentials, i18n)?;
            let literals = plan
                .steps
                .iter()
                .flat_map(|step| step.literal_variables())
                .collect::<std::collections::BTreeSet<_>>();
            if !literals.is_empty() {
                warning = Some(
                    i18n.t("settings_view.terminal.triggers.literal_variables")
                        .replace(
                            "{{variables}}",
                            &literals.into_iter().collect::<Vec<_>>().join(", "),
                        ),
                );
            }
        }
        Ok((actions, warning))
    }
}

fn compile(
    actions: &LoginActions,
    credentials: &[Credential],
    i18n: &I18n,
) -> Result<Plan, String> {
    let steps = compile_steps(actions, credentials).map_err(|error| match error {
        LoginError::InvalidPlan => i18n.t("ssh.login_actions.failed"),
        LoginError::InvalidStep(index) => i18n
            .t("ssh.login_actions.invalid")
            .replace("{{step}}", &index.to_string()),
        LoginError::CredentialRequired => i18n.t("ssh.login_actions.credential_hint"),
    })?;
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
