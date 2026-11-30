//! Walking a board list, and telling closed postings apart.

use std::collections::{BTreeSet, HashSet};

use nv_core::{BoardRef, Portal, Posting, PostingKey, Timestamp};

use crate::{Feed, FeedError};

/// One board that could not be read in a sweep.
#[derive(Debug)]
pub struct BoardFailure {
    pub board: BoardRef,
    pub error: FeedError,
}

/// The result of one pass over a board list.
#[derive(Debug, Default)]
pub struct SweepReport {
    /// Every posting read, de-duplicated by key, in board order.
    pub postings: Vec<Posting>,
    /// Boards that failed (network, status, unreadable body). Their postings are unknown, not
    /// closed.
    pub failed_boards: Vec<BoardFailure>,
    /// Entries skipped as unreadable across all boards.
    pub skipped: usize,
    /// Boards read successfully (an empty board counts: it has no open postings).
    pub swept: Vec<BoardRef>,
    /// The `now` the sweep was started with.
    pub started: Timestamp,
}

fn board_id(b: &BoardRef) -> (Portal, String) {
    (b.portal, b.board.trim().to_ascii_lowercase())
}

/// Read each board once, in order, one at a time (the feed's per-host limit spaces the requests).
/// A failing board is recorded and the sweep goes on. A board whose every entry was unreadable is
/// a failure, so a changed response shape never reads as "everything closed".
pub async fn sweep(feed: &dyn Feed, boards: &[BoardRef], now: Timestamp) -> SweepReport {
    let mut report = SweepReport {
        started: now,
        ..SweepReport::default()
    };
    let mut seen_boards = HashSet::new();
    let mut seen_keys = HashSet::new();
    for board in boards {
        if !seen_boards.insert(board_id(board)) {
            continue;
        }
        match feed.list_board_counted(board).await {
            Ok(listing) if listing.postings.is_empty() && listing.skipped > 0 => {
                report.skipped += listing.skipped;
                report.failed_boards.push(BoardFailure {
                    board: board.clone(),
                    error: FeedError::Parse(format!(
                        "all {} postings were unreadable",
                        listing.skipped
                    )),
                });
            }
            Ok(listing) => {
                report.skipped += listing.skipped;
                for p in listing.postings {
                    if seen_keys.insert(p.key.clone()) {
                        report.postings.push(p);
                    }
                }
                report.swept.push(board.clone());
            }
            Err(error) => {
                tracing::warn!(portal = %board.portal, board = %board.board, %error, "board failed");
                report.failed_boards.push(BoardFailure {
                    board: board.clone(),
                    error,
                });
            }
        }
    }
    report
}

/// Postings that closed: listed in the previous sweep of a board, absent now. Only boards this
/// sweep read successfully decide anything; keys on failed or unswept boards are never closed.
pub fn closed_postings(previous: &[PostingKey], report: &SweepReport) -> BTreeSet<PostingKey> {
    let swept: HashSet<(Portal, String)> = report.swept.iter().map(board_id).collect();
    let open: HashSet<&PostingKey> = report.postings.iter().map(|p| &p.key).collect();
    previous
        .iter()
        .filter(|k| swept.contains(&(k.portal, k.board.to_ascii_lowercase())))
        .filter(|k| !open.contains(k))
        .cloned()
        .collect()
}
