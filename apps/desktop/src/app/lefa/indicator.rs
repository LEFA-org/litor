//! What the status bar says about LEFA (LF-16), and when it says it.
//!
//! The right end of the status bar holds one health line. The most urgent
//! thing wins it:
//!
//! > Sync failed › Conflict › model findings › Syncing › Update available ›
//! > Local changes › Offline › Synced › Not linked.
//!
//! When LEFA wins, its words show. When the model's findings win, LEFA stays
//! as its grey icon alone, just left of the findings, and hover shows its
//! words. When Sync failed or Conflict wins, the findings leave the bar for
//! that time; they stay on the Analyze rail. With no account the bar says
//! nothing about LEFA at all.

use litor_lefa::LinkState;

use super::{AccountState, Activity};

/// One state of the indicator, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Indicator {
    SyncFailed,
    Conflict,
    /// With the fraction done, when there is one.
    Syncing(Option<f32>),
    UpdateAvailable,
    LocalChanges,
    Offline,
    /// Signed in, but the server refused the token.
    Reconnect,
    /// The document is linked by another LEFA account: nothing to sync
    /// from here as this one.
    OtherAccount,
    Synced,
    NotLinked,
}

impl Indicator {
    /// Where it stands against the model's findings, which sit between
    /// Conflict and Syncing: lower is more urgent.
    pub fn rank(self) -> u8 {
        match self {
            Self::SyncFailed => 0,
            Self::Conflict => 1,
            Self::Syncing(_) => 3,
            Self::UpdateAvailable => 4,
            Self::LocalChanges => 5,
            Self::Offline | Self::Reconnect | Self::OtherAccount => 6,
            Self::Synced => 7,
            Self::NotLinked => 8,
        }
    }

    /// Whether it beats the model's findings to the bar.
    pub fn beats_findings(self) -> bool {
        self.rank() < FINDINGS_RANK
    }
}

/// Where the model's findings rank.
const FINDINGS_RANK: u8 = 2;

/// The indicator for an account, the open document's link and whatever
/// sync is running. `None`: nothing to say (no account).
pub fn indicator(account: &AccountState, link: LinkState, activity: Option<&Activity>) -> Option<Indicator> {
    match account {
        AccountState::SignedOut | AccountState::Checking => return None,
        _ => {}
    }
    if let Some(activity) = activity {
        return Some(if activity.error.is_some() { Indicator::SyncFailed } else { Indicator::Syncing(activity.progress) });
    }
    if link == LinkState::Conflict {
        return Some(Indicator::Conflict);
    }
    match account {
        AccountState::ReconnectNeeded => return Some(Indicator::Reconnect),
        AccountState::Offline => {
            // Changes here are still worth saying while offline; nothing
            // from the server can be.
            return Some(if link.has_local_changes() { Indicator::LocalChanges } else { Indicator::Offline });
        }
        _ => {}
    }
    Some(match link {
        LinkState::NotLinked => Indicator::NotLinked,
        LinkState::Synced => Indicator::Synced,
        LinkState::LocalChanges => Indicator::LocalChanges,
        LinkState::UpdateAvailable => Indicator::UpdateAvailable,
        LinkState::Conflict => Indicator::Conflict,
        LinkState::OtherAccount => Indicator::OtherAccount,
    })
}

/// How the indicator is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shown {
    /// Not at all.
    Nothing,
    /// Its icon, grey, with its words on hover.
    Icon(Indicator),
    /// Icon and words.
    Words(Indicator),
}

/// The bar's rule: what LEFA shows, and whether the findings keep their
/// line.
pub fn rule(indicator: Option<Indicator>, has_findings: bool) -> (Shown, bool) {
    match indicator {
        None => (Shown::Nothing, true),
        Some(i) if i.beats_findings() => (Shown::Words(i), false),
        Some(i) if has_findings => (Shown::Icon(i), true),
        Some(i) => (Shown::Words(i), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> litor_lefa::Me {
        serde_json::from_value(super::super::tests::me_json("creator")).unwrap()
    }

    #[test]
    fn no_account_says_nothing_and_leaves_the_findings() {
        for account in [AccountState::SignedOut, AccountState::Checking] {
            let i = indicator(&account, LinkState::Conflict, None);
            assert_eq!(i, None);
            assert_eq!(rule(i, true), (Shown::Nothing, true));
        }
    }

    #[test]
    fn the_most_urgent_wins_in_the_designs_order() {
        let on = AccountState::Connected(me());
        let failed = Activity { error: Some("Connection lost".into()), ..Activity::default() };
        let running = Activity { progress: Some(0.68), ..Activity::default() };
        assert_eq!(indicator(&on, LinkState::Conflict, Some(&failed)), Some(Indicator::SyncFailed));
        assert_eq!(indicator(&on, LinkState::Conflict, Some(&running)), Some(Indicator::Syncing(Some(0.68))));
        assert_eq!(indicator(&on, LinkState::Conflict, None), Some(Indicator::Conflict));
        assert_eq!(indicator(&on, LinkState::UpdateAvailable, None), Some(Indicator::UpdateAvailable));
        assert_eq!(indicator(&on, LinkState::LocalChanges, None), Some(Indicator::LocalChanges));
        assert_eq!(indicator(&on, LinkState::Synced, None), Some(Indicator::Synced));
        assert_eq!(indicator(&on, LinkState::NotLinked, None), Some(Indicator::NotLinked));
        assert_eq!(indicator(&AccountState::Offline, LinkState::Synced, None), Some(Indicator::Offline));
        assert_eq!(indicator(&AccountState::Offline, LinkState::LocalChanges, None), Some(Indicator::LocalChanges));
        assert_eq!(indicator(&AccountState::ReconnectNeeded, LinkState::Synced, None), Some(Indicator::Reconnect));
        assert_eq!(indicator(&on, LinkState::OtherAccount, None), Some(Indicator::OtherAccount));
        assert_eq!(indicator(&AccountState::Offline, LinkState::OtherAccount, None), Some(Indicator::Offline));
        assert!(!Indicator::OtherAccount.beats_findings(), "nothing is wrong with the model");
        let order = [
            Indicator::SyncFailed,
            Indicator::Conflict,
            Indicator::Syncing(None),
            Indicator::UpdateAvailable,
            Indicator::LocalChanges,
            Indicator::Offline,
            Indicator::Synced,
            Indicator::NotLinked,
        ];
        assert!(order.windows(2).all(|w| w[0].rank() < w[1].rank()), "LF-16's order");
    }

    #[test]
    fn findings_sit_between_conflict_and_syncing() {
        // Sync failed and Conflict take the bar; the findings leave it.
        assert_eq!(rule(Some(Indicator::SyncFailed), true), (Shown::Words(Indicator::SyncFailed), false));
        assert_eq!(rule(Some(Indicator::Conflict), true), (Shown::Words(Indicator::Conflict), false));
        // Everything else gives way to findings, as an icon.
        for i in [Indicator::Syncing(Some(0.5)), Indicator::UpdateAvailable, Indicator::LocalChanges, Indicator::Offline, Indicator::Synced, Indicator::NotLinked] {
            assert_eq!(rule(Some(i), true), (Shown::Icon(i), true), "{i:?}");
            assert_eq!(rule(Some(i), false), (Shown::Words(i), true), "{i:?} alone has the words");
        }
    }
}
