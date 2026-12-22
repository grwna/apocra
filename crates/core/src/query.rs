//! Portable search, suggestion and filter helpers.

use crate::vault::{Account, SecretEntry, TagId};

/// Canonical comparison key for platform, email, username and tag names.
pub fn normalise(value: &str) -> String {
    value.trim().to_lowercase()
}

/// Suggests existing values matching `typed`.
///
/// Prefix matches come before substring matches, each group ordered
/// alphabetically ignoring case. Returns an empty list when nothing matches or
/// when the only match already equals the typed text.
pub fn suggest(values: &[String], typed: &str) -> Vec<String> {
    let needle = normalise(typed);
    let mut prefix: Vec<String> = Vec::new();
    let mut contains: Vec<String> = Vec::new();

    for value in values {
        let key = normalise(value);
        if key.is_empty() {
            continue;
        }
        if needle.is_empty() || key.starts_with(&needle) {
            prefix.push(value.clone());
        } else if key.contains(&needle) {
            contains.push(value.clone());
        }
    }

    prefix.sort_by_cached_key(|v| normalise(v));
    contains.sort_by_cached_key(|v| normalise(v));
    prefix.extend(contains);

    if prefix.len() == 1 && normalise(&prefix[0]) == needle {
        return Vec::new();
    }
    prefix
}

/// Combined search and facet filter for the account list.
///
/// An account must satisfy `text` AND `platform` AND `email` AND `tags`.
/// Within each of `platform`, `email` and `tags`, matching any selected
/// value is enough; an empty list means no restriction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    /// Empty means all; otherwise any listed platform matches.
    pub platform: Vec<String>,
    /// Empty means all; otherwise any listed email matches.
    pub email: Vec<String>,
    pub tags: Vec<TagId>,
}

impl Filter {
    pub fn is_active(&self) -> bool {
        !self.platform.is_empty() || !self.email.is_empty() || !self.tags.is_empty()
    }

    pub fn clear_facets(&mut self) {
        self.platform.clear();
        self.email.clear();
        self.tags.clear();
    }

    pub fn matches(&self, account: &Account) -> bool {
        let text = normalise(&self.text);
        if !text.is_empty()
            && !normalise(&account.platform).contains(&text)
            && !normalise(&account.email).contains(&text)
            && !normalise(&account.username).contains(&text)
        {
            return false;
        }

        if !self.platform.is_empty() {
            let own = normalise(&account.platform);
            if !self.platform.iter().any(|p| normalise(p) == own) {
                return false;
            }
        }

        if !self.email.is_empty() {
            let own = normalise(&account.email);
            if !self.email.iter().any(|e| normalise(e) == own) {
                return false;
            }
        }

        self.tags.is_empty() || self.tags.iter().any(|t| account.tags.contains(t))
    }

    /// Matches a secret entry against `text` (name, key, and Visible value) and
    /// `tags`. Ignores account-only `platform` and `email` facets.
    pub fn matches_secret(&self, secret: &SecretEntry) -> bool {
        let text = normalise(&self.text);
        if !text.is_empty() {
            let in_name = normalise(&secret.name).contains(&text);
            let in_key = normalise(&secret.key).contains(&text);
            let in_value = secret
                .visible_value
                .as_ref()
                .is_some_and(|v| normalise(v).contains(&text));
            if !in_name && !in_key && !in_value {
                return false;
            }
        }
        self.tags.is_empty() || self.tags.iter().any(|t| secret.tags.contains(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    fn acct(platform: &str, email: &str, username: &str, tags: &[TagId]) -> Account {
        Account {
            id: [0; 16],
            platform: Zeroizing::new(platform.to_owned()),
            email: Zeroizing::new(email.to_owned()),
            username: Zeroizing::new(username.to_owned()),
            tags: tags.to_vec(),
            damaged: false,
        }
    }

    #[test]
    fn normalise_trims_and_lowercases() {
        assert_eq!(normalise("  GitHub  "), "github");
        assert_eq!(normalise("\tAlice@Example.COM "), "alice@example.com");
    }

    #[test]
    fn suggest_orders_prefix_before_substring_and_hides_exact_only_match() {
        let values = vec![
            "MyGit".to_owned(),
            "GitLab".to_owned(),
            "github".to_owned(),
            "Bitbucket".to_owned(),
        ];

        assert_eq!(
            suggest(&values, ""),
            vec!["Bitbucket", "github", "GitLab", "MyGit"]
        );
        assert_eq!(suggest(&values, "git"), vec!["github", "GitLab", "MyGit"]);
        assert_eq!(
            suggest(&values, "  GIT "),
            vec!["github", "GitLab", "MyGit"]
        );
        assert!(suggest(&values, "github").is_empty());
        assert!(suggest(&values, "zzz").is_empty());
    }

    #[test]
    fn filter_combines_text_platform_email_and_any_tag() {
        let t1 = [1u8; 16];
        let t2 = [2u8; 16];
        let t3 = [3u8; 16];
        let gh = acct("GitHub", "alice@x.com", "ali", &[t1]);
        let gl = acct("GitLab", "alice@x.com", "ali", &[t2]);
        let notes = acct("Notes", "bob@x.com", "bobby", &[t3]);

        let all = Filter::default();
        assert!(!all.is_active());
        assert!(all.matches(&gh));
        assert!(all.matches(&gl));
        assert!(all.matches(&notes));

        let by_text = Filter {
            text: "  BOB ".to_owned(),
            ..Filter::default()
        };
        assert!(!by_text.matches(&gh));
        assert!(by_text.matches(&notes));

        let by_platform = Filter {
            platform: vec!["github".to_owned()],
            ..Filter::default()
        };
        assert!(by_platform.is_active());
        assert!(by_platform.matches(&gh));
        assert!(!by_platform.matches(&gl));

        let by_email = Filter {
            email: vec!["ALICE@X.COM".to_owned()],
            ..Filter::default()
        };
        assert!(by_email.matches(&gh));
        assert!(by_email.matches(&gl));
        assert!(!by_email.matches(&notes));

        let multi_platform = Filter {
            platform: vec!["github".to_owned(), " NOTES ".to_owned()],
            ..Filter::default()
        };
        assert!(multi_platform.matches(&gh));
        assert!(!multi_platform.matches(&gl));
        assert!(multi_platform.matches(&notes));

        let multi_email = Filter {
            email: vec!["bob@x.com".to_owned(), "ALICE@x.com".to_owned()],
            ..Filter::default()
        };
        assert!(multi_email.matches(&gh));
        assert!(multi_email.matches(&gl));
        assert!(multi_email.matches(&notes));
        let mut cleared = multi_email;
        cleared.clear_facets();
        assert!(!cleared.is_active());

        let by_tags = Filter {
            tags: vec![t1, t3],
            ..Filter::default()
        };
        assert!(by_tags.matches(&gh));
        assert!(!by_tags.matches(&gl));
        assert!(by_tags.matches(&notes));

        let combined = Filter {
            text: "git".to_owned(),
            platform: vec!["GitHub".to_owned()],
            email: vec!["alice@x.com".to_owned()],
            tags: vec![t1, t2],
        };
        assert!(combined.matches(&gh));
        assert!(!combined.matches(&gl));
        assert!(!combined.matches(&notes));
    }

    #[test]
    fn filter_matches_secret_by_name_key_visible_value_and_tag() {
        use crate::vault::SecretLevel;

        let t1 = [1u8; 16];
        let t2 = [2u8; 16];
        let visible = SecretEntry {
            id: [1; 16],
            name: Zeroizing::new("API Base".to_owned()),
            key: Zeroizing::new("API_URL".to_owned()),
            level: SecretLevel::Visible,
            visible_value: Some(Zeroizing::new("https://example.test".to_owned())),
            tags: vec![t1],
            damaged: false,
        };
        let hidden = SecretEntry {
            id: [2; 16],
            name: Zeroizing::new("Deploy Token".to_owned()),
            key: Zeroizing::new("DEPLOY_KEY".to_owned()),
            level: SecretLevel::Hidden,
            visible_value: None,
            tags: vec![t2],
            damaged: false,
        };

        let by_val = Filter {
            text: "example.test".to_owned(),
            platform: vec!["ignored".to_owned()],
            email: vec!["ignored@x.com".to_owned()],
            tags: vec![t1],
        };
        assert!(by_val.matches_secret(&visible));
        assert!(!by_val.matches_secret(&hidden));

        let by_key = Filter {
            text: "deploy".to_owned(),
            ..Filter::default()
        };
        assert!(!by_key.matches_secret(&visible));
        assert!(by_key.matches_secret(&hidden));
    }
}
