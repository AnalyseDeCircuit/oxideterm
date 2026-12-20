//! Group active SSH nodes without merging connection or terminal identities.
//! Group order is stable; each host may apply its own sibling sort policy.
use std::collections::HashMap;

/// Placeholder label for SSH nodes without a username. Punctuation keeps it out
/// of the locale catalogs.
const SESSION_HOST_GROUP_UNKNOWN_USER: &str = "—";

pub struct SessionUserGroup<T> {
    pub key: String,
    pub label: String,
    pub members: Vec<T>,
}

pub struct SessionHostGroup<T> {
    pub key: String,
    pub label: String,
    pub users: Vec<SessionUserGroup<T>>,
    user_indices: HashMap<String, usize>,
}

pub fn cluster<T>(
    rows: impl IntoIterator<Item = T>,
    endpoint: impl Fn(&T) -> Option<(&str, &str)>,
) -> (Vec<SessionHostGroup<T>>, Vec<T>) {
    let mut host_indices = HashMap::<String, usize>::new();
    let mut hosts = Vec::<SessionHostGroup<T>>::new();
    let mut passthrough = Vec::new();

    for row in rows {
        let Some((host, user)) = endpoint(&row) else {
            passthrough.push(row);
            continue;
        };
        let host = host.trim();
        if host.is_empty() {
            passthrough.push(row);
            continue;
        }
        let host_key = host.to_lowercase();
        let host_index = match host_indices.get(&host_key) {
            Some(index) => *index,
            None => {
                hosts.push(SessionHostGroup {
                    key: host_key.clone(),
                    // First spelling seen wins so the header matches the label
                    // the user typed for that connection.
                    label: host.to_string(),
                    users: Vec::new(),
                    user_indices: HashMap::new(),
                });
                let index = hosts.len() - 1;
                host_indices.insert(host_key, index);
                index
            }
        };
        let host_group = &mut hosts[host_index];
        let user_key = user.to_owned();
        let user_index = match host_group.user_indices.get(&user_key) {
            Some(index) => *index,
            None => {
                host_group.users.push(SessionUserGroup {
                    key: user_key.clone(),
                    label: if user_key.is_empty() {
                        SESSION_HOST_GROUP_UNKNOWN_USER.to_string()
                    } else {
                        user_key.clone()
                    },
                    members: Vec::new(),
                });
                let index = host_group.users.len() - 1;
                host_group.user_indices.insert(user_key, index);
                index
            }
        };
        host_group.users[user_index].members.push(row);
    }
    (hosts, passthrough)
}

pub fn connection_names<'a>(values: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut names = Vec::new();
    for value in values {
        if !names.contains(&value) {
            names.push(value);
        }
    }
    (!names.is_empty()).then(|| names.join(" · "))
}
pub mod rows;
