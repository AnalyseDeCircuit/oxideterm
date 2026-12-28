//! Untrusted labels belong to view-only details, never tab identities or connection routing.
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_terminal_emulator::signals::{Activity, Need, State};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivityIndicator {
    pub icon: LucideIcon,
    pub color: u32,
    pub progress: Option<u8>,
    pub attention: bool,
}

pub fn indicator(
    activity: &Activity,
    tokens: &oxideterm_theme::ThemeTokens,
) -> Option<ActivityIndicator> {
    let task = activity.primary()?;
    let (icon, color, progress, attention) = match task.state {
        State::Idle => return None,
        State::Working => (
            LucideIcon::LoaderCircle,
            tokens.ui.accent,
            task.progress,
            false,
        ),
        State::Done => (LucideIcon::Check, tokens.ui.success, None, false),
        State::Warning => (
            LucideIcon::AlertTriangle,
            tokens.ui.warning,
            task.progress,
            true,
        ),
        State::Error => (LucideIcon::X, tokens.ui.error, task.progress, true),
        State::Blocked => {
            let icon = match task.need {
                Some(Need::Authentication) => LucideIcon::KeyRound,
                Some(Need::Permission) => LucideIcon::ShieldAlert,
                Some(Need::Question) => LucideIcon::HelpCircle,
                None => LucideIcon::Clock,
            };
            (icon, tokens.ui.warning, task.progress, true)
        }
    };
    Some(ActivityIndicator {
        icon,
        color,
        progress,
        attention,
    })
}

pub fn progress(
    activity: &Activity,
    tokens: &oxideterm_theme::ThemeTokens,
) -> Option<(Option<u8>, u32)> {
    let task = activity.primary()?;
    let color = match task.state {
        State::Warning => tokens.ui.warning,
        State::Error => tokens.ui.error,
        State::Working => tokens.ui.accent,
        State::Blocked if task.progress.is_some() => tokens.ui.warning,
        _ => return None,
    };
    Some((task.progress, color))
}

pub fn badge(activity: &Activity) -> String {
    let Some(r) = activity.primary() else {
        return String::new();
    };
    let icon = match r.state {
        State::Idle => return String::new(),
        State::Working => "●",
        State::Done => "✓",
        State::Warning => "⚠",
        State::Error => "✕",
        State::Blocked => match r.need {
            Some(Need::Question) => "?",
            _ => "!",
        },
    };
    match r.progress {
        Some(p) => format!("{icon} {p}% "),
        None => format!("{icon} "),
    }
}

pub fn context(activity: &Activity) -> String {
    let mut parts = Vec::new();
    for c in activity.contexts.iter().rev().take(4).rev() {
        let label = c
            .container
            .as_ref()
            .or(c.target_host.as_ref())
            .or(c.target_user.as_ref())
            .or(c.command.as_ref())
            .or(c.host.as_ref())
            .or(c.user.as_ref())
            .or(c.kind.as_ref());
        if let Some(label) = label {
            parts.push(label.chars().take(28).collect::<String>());
        }
    }
    parts.join(" › ")
}

pub fn details(activity: &Activity, i18n: &oxideterm_i18n::I18n) -> String {
    let mut lines = Vec::new();
    let path = context(activity);
    if !path.is_empty() {
        lines.push(path);
    }
    for r in activity.records.iter().rev().take(10) {
        let key = match r.state {
            State::Working => "settings_view.terminal.task_working",
            State::Done => "settings_view.terminal.task_done",
            State::Idle => "settings_view.terminal.task_idle",
            State::Error => "settings_view.terminal.task_error",
            State::Warning => "settings_view.terminal.task_warning",
            State::Blocked => match r.need {
                Some(Need::Authentication) => "settings_view.terminal.task_auth",
                Some(Need::Permission) => "settings_view.terminal.task_permission",
                Some(Need::Question) => "settings_view.terminal.task_question",
                None => "settings_view.terminal.task_wait",
            },
        };
        let mut line = i18n.t(key);
        if let Some(p) = r.progress {
            line.push_str(&format!(" {p}%"));
        }
        for field in [
            activity.application(r),
            r.title.as_ref().map(|s| s.as_str()),
            r.message.as_ref().map(|s| s.as_str()),
        ]
        .into_iter()
        .flatten()
        {
            line.push_str(" · ");
            line.extend(field.chars().take(100));
        }
        lines.push(line);
    }
    lines.join("\n")
}
