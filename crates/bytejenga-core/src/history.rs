//! Verified candidate history with undo and branching.

use crate::candidate::Candidate;
use crate::engine::AcceptedMove;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryNode {
    pub id: usize,
    pub parent: Option<usize>,
    pub candidate: Candidate,
    pub size: u64,
    pub sha256: String,
    /// The accepted move that produced this node from its parent.
    pub via: Option<AcceptedMove>,
    /// `auto`, `manual`, or `root`.
    pub source: String,
}

/// A tree of verified candidates. Every node was accepted by the oracle
/// (the root is the validated original).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct History {
    nodes: Vec<HistoryNode>,
    head: usize,
    capacity: usize,
}

impl History {
    pub fn new(root: Candidate, sha256: String, capacity: usize) -> Self {
        let size = root.len();
        History {
            nodes: vec![HistoryNode {
                id: 0,
                parent: None,
                candidate: root,
                size,
                sha256,
                via: None,
                source: "root".into(),
            }],
            head: 0,
            capacity: capacity.max(2),
        }
    }

    pub fn head(&self) -> &HistoryNode {
        &self.nodes[self.head]
    }

    pub fn head_id(&self) -> usize {
        self.head
    }

    pub fn nodes(&self) -> &[HistoryNode] {
        &self.nodes
    }

    pub fn get(&self, id: usize) -> Option<&HistoryNode> {
        self.nodes.get(id)
    }

    pub fn is_full(&self) -> bool {
        self.nodes.len() >= self.capacity
    }

    /// Append a child of the current head and move head to it.
    pub fn push(
        &mut self,
        candidate: Candidate,
        mv: AcceptedMove,
        source: &str,
    ) -> Result<usize, String> {
        if self.is_full() {
            return Err(format!("history limit of {} nodes reached", self.capacity));
        }
        let id = self.nodes.len();
        self.nodes.push(HistoryNode {
            id,
            parent: Some(self.head),
            size: candidate.len(),
            sha256: mv.candidate_sha256.clone(),
            candidate,
            via: Some(mv),
            source: source.into(),
        });
        self.head = id;
        Ok(id)
    }

    /// Move head to an earlier node (undo / branch point).
    pub fn checkout(&mut self, id: usize) -> Result<(), String> {
        if id >= self.nodes.len() {
            return Err(format!("no history node {}", id));
        }
        self.head = id;
        Ok(())
    }

    /// Accepted moves from root to `id`.
    pub fn path_moves(&self, id: usize) -> Vec<AcceptedMove> {
        let mut out = Vec::new();
        let mut cur = Some(id);
        while let Some(i) = cur {
            let n = &self.nodes[i];
            if let Some(m) = &n.via {
                out.push(m.clone());
            }
            cur = n.parent;
        }
        out.reverse();
        out
    }
}
