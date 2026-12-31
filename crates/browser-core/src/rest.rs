//! When a tab in the background may rest.

use std::time::Duration;

/// Why a tab in the background has to stay as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Shown,
    /// Pages of one site can wait for each other, so none of them stops while
    /// another one is on the screen.
    SameSite,
    Loading,
    Question,
    Download,
    Capture,
    Sound,
    Edited,
    Notifications,
    Pinned,
    /// The page asked to stay when it was about to be unloaded.
    Leave,
    /// Loading it again would send a form again, or fail.
    Posted,
    /// Unloading forgets where Back and Forward lead.
    History,
}

impl Keep {
    pub const ALL: [Self; 13] = [
        Self::Shown,
        Self::SameSite,
        Self::Loading,
        Self::Question,
        Self::Download,
        Self::Capture,
        Self::Sound,
        Self::Edited,
        Self::Notifications,
        Self::Pinned,
        Self::Leave,
        Self::Posted,
        Self::History,
    ];

    /// A paused page loses nothing, so some reasons only speak against
    /// unloading.
    fn may_pause(self) -> bool {
        matches!(self, Self::Leave | Self::Posted | Self::History)
    }

    /// The user can unload this page, but it does not happen by itself.
    pub fn may_unload_on_request(self) -> bool {
        matches!(
            self,
            Self::SameSite | Self::Notifications | Self::Pinned | Self::History
        )
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::SameSite => "same site as the shown page",
            Self::Loading => "loading",
            Self::Question => "waits for an answer",
            Self::Download => "downloads a file",
            Self::Capture => "uses the camera or microphone",
            Self::Sound => "played sound",
            Self::Edited => "you entered something",
            Self::Notifications => "may send notifications",
            Self::Pinned => "pinned",
            Self::Leave => "asked to stay open",
            Self::Posted => "result of a form",
            Self::History => "has a history",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    Run,
    /// The page stays in memory but does nothing.
    Pause,
    /// The page is loaded again when its tab is selected.
    Unload,
}

/// What to do with a tab that was hidden for this long. A limit of None turns
/// that step off.
pub fn rest(
    hidden: Duration,
    keeps: &[Keep],
    pause: Option<Duration>,
    unload: Option<Duration>,
) -> Rest {
    let over = |limit: Option<Duration>| limit.is_some_and(|limit| hidden >= limit);
    if !keeps.iter().all(|reason| reason.may_pause()) {
        Rest::Run
    } else if keeps.is_empty() && over(unload) {
        Rest::Unload
    } else if over(pause) {
        Rest::Pause
    } else {
        Rest::Run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_in_use_never_rest() {
        let short = Some(Duration::from_secs(1));
        let day = Duration::from_secs(86_400);
        for keep in Keep::ALL {
            let result = rest(day, &[keep], short, short);
            let expected = match keep {
                Keep::Leave | Keep::Posted | Keep::History => Rest::Pause,
                _ => Rest::Run,
            };
            assert_eq!(result, expected, "{keep:?}");
        }
        let posted_and_edited = [Keep::Posted, Keep::Edited];
        assert_eq!(rest(day, &posted_and_edited, short, short), Rest::Run);
    }

    #[test]
    fn steps_follow_their_limits() {
        let at = |hidden, pause, unload| {
            let limit = |n: Option<u64>| n.map(Duration::from_secs);
            rest(
                Duration::from_secs(hidden),
                &[],
                limit(pause),
                limit(unload),
            )
        };
        assert_eq!(at(4, Some(5), Some(60)), Rest::Run);
        assert_eq!(at(5, Some(5), Some(60)), Rest::Pause);
        assert_eq!(at(60, Some(5), Some(60)), Rest::Unload);
        assert_eq!(at(900, Some(5), None), Rest::Pause);
        assert_eq!(at(900, None, None), Rest::Run);
    }
}
