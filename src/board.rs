//! Everything a picture of the chains needs in one read: every open thread
//! with all its beads, the slot limit, and optionally recently closed
//! threads. The desktop app in `app/` shows this; it is plain data so any
//! other front end can use it too.

use std::collections::HashMap;

use anyhow::Result;
use serde::Serialize;

use crate::store::{Store, ThreadOut, ThreadSummary, now};

/// How many closed threads the board includes when asked for them.
pub const CLOSED_LIMIT: usize = 30;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Board {
    /// When this snapshot was read, UTC.
    pub generated_at: String,
    /// How durations are counted, for example "working hours only, mon tue ...".
    pub time_basis: String,
    /// Open threads right now.
    pub open: i64,
    /// The open thread limit, when one is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slots_left: Option<i64>,
    pub include_closed: bool,
    /// Every thread that missed its deadline, open or closed, whatever
    /// `include_closed` says. The app draws one kitten per thread.
    pub missed_deadlines: Vec<ThreadSummary>,
    /// Open threads oldest first, so each keeps its slot, then closed
    /// threads newest first when `include_closed` is set.
    pub threads: Vec<BoardThread>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BoardThread {
    #[serde(flatten)]
    pub thread: ThreadOut,
    /// For an open thread: how long its head has waited, in working time.
    /// A thread with no open bead counts from its last change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited_wall: Option<String>,
    /// Who the current bead waits on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting_on: Vec<String>,
}

impl Store {
    /// Read the whole board. Read only.
    pub fn board(&self, include_closed: bool) -> Result<Board> {
        let open = self.list_open()?;
        let heads: HashMap<i64, _> = open.threads.into_iter().map(|h| (h.thread_id, h)).collect();

        let mut threads = Vec::new();
        for id in self.thread_ids(include_closed, CLOSED_LIMIT)? {
            let thread = self.show_thread(id)?;
            let head = heads.get(&id);
            threads.push(BoardThread {
                waited: head.map(|h| h.waited.clone()),
                waited_wall: head.map(|h| h.waited_wall.clone()),
                waiting_on: head.map(|h| h.waiting_on.clone()).unwrap_or_default(),
                thread,
            });
        }
        Ok(Board {
            generated_at: now(),
            time_basis: open.time_basis,
            open: open.open,
            limit: open.limit,
            slots_left: open.slots_left,
            include_closed,
            missed_deadlines: self.missed_deadlines()?,
            threads,
        })
    }
}
