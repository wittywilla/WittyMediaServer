// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! HLS errors and what they mean to the player (LIB2-059).

/// Why a playlist or segment could not be given.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HlsError {
    /// The wait for a segment ran out while FFmpeg, still running, was making the ones before it: a machine slower than the
    /// stream. Nothing failed, and the segment is coming, so the server answers 503 with Retry-After, which every player
    /// tries again, rather than 500, which the apps took for a failure and stopped on.
    #[error("the server is still converting this part; ask again ({0})")]
    StillMaking(String),
    /// A newer request moved the stream elsewhere before this one's segment was made, as when a viewer skips several times
    /// in a row. Nothing is wrong with the stream; a player that still wants the segment asks again (503).
    #[error("the stream moved to another place; ask again")]
    Superseded,
    /// The stream was ended (its viewer left, the screen time ran out, or the server is going) while this request waited.
    #[error("this stream has ended")]
    Ended,
    /// As many transcodes are running as the server allows, and all of them have someone watching.
    #[error(
        "this server converts as many streams as it can; try again when another has finished (the server's owner can \
         raise the limit, max-transcodes)"
    )]
    Busy,
    /// No such segment.
    #[error("segment out of range")]
    OutOfRange,
    /// A growing stream has no such file any more; open it again.
    #[error("this stream has no such segment; open it again")]
    Gone,
    /// The wait ran out and FFmpeg never got going, or is gone. What it said is in the log, not here: the error reaches
    /// viewers, and a cut-off path in it would get past what hides paths from them.
    #[error("{0}")]
    TooSlow(String),
    /// FFmpeg ended before making the segment.
    #[error("transcode ended before segment {segment}: {said}")]
    Failed {
        /// The segment asked for.
        segment: u32,
        /// The end of what FFmpeg said.
        said: String,
    },
    /// The viewer is no longer allowed to watch (screen time).
    #[error("this stream is not allowed now")]
    NotAllowed,
    /// The session's name can't be a folder the clean-up would recognise.
    #[error("not a name a stream may have: {0}")]
    BadName(String),
    /// FFmpeg could not be started, or the folder made.
    #[error("{0}")]
    Spawn(String),
}

/// What the player is told to do about an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    /// Still making, superseded or busy: answer 503 with Retry-After; the player asks again and counts no failure.
    Retry,
    /// The stream is over for this viewer: 404 or 410; the player opens it again.
    Over,
    /// A failure: 500.
    Failure,
}

impl HlsError {
    /// What the player should do (LIB2-059).
    pub fn meaning(&self) -> Meaning {
        match self {
            HlsError::StillMaking(_) | HlsError::Superseded | HlsError::Busy => Meaning::Retry,
            HlsError::Ended | HlsError::Gone | HlsError::OutOfRange | HlsError::NotAllowed => Meaning::Over,
            HlsError::TooSlow(_) | HlsError::Failed { .. } | HlsError::BadName(_) | HlsError::Spawn(_) => {
                Meaning::Failure
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_mean_what_players_need() {
        assert_eq!(HlsError::StillMaking(String::new()).meaning(), Meaning::Retry);
        assert_eq!(HlsError::Superseded.meaning(), Meaning::Retry);
        assert_eq!(HlsError::Busy.meaning(), Meaning::Retry);
        assert_eq!(HlsError::Ended.meaning(), Meaning::Over);
        assert_eq!(HlsError::TooSlow("x".into()).meaning(), Meaning::Failure);
        assert_eq!(
            HlsError::Failed { segment: 3, said: "boom".into() }.to_string(),
            "transcode ended before segment 3: boom"
        );
    }
}
