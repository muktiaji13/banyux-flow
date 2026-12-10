use std::collections::VecDeque;

use crate::schema::WorkflowDocument;

const MAX_UNDO_DEPTH: usize = 100;

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub label: String,
    pub snapshot: WorkflowDocument,
}

#[derive(Debug, Clone, Default)]
pub struct UndoRedoHistory {
    undo_stack: VecDeque<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
}

impl UndoRedoHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_before_mutation(&mut self, label: impl Into<String>, current: &WorkflowDocument) {
        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(HistoryEntry {
            label: label.into(),
            snapshot: current.clone(),
        });
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, current: &WorkflowDocument) -> Option<(String, WorkflowDocument)> {
        let entry = self.undo_stack.pop_back()?;
        self.redo_stack.push(HistoryEntry {
            label: entry.label.clone(),
            snapshot: current.clone(),
        });
        Some((entry.label, entry.snapshot))
    }

    pub fn redo(&mut self, current: &WorkflowDocument) -> Option<(String, WorkflowDocument)> {
        let entry = self.redo_stack.pop()?;
        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(HistoryEntry {
            label: entry.label.clone(),
            snapshot: current.clone(),
        });
        Some((entry.label, entry.snapshot))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}
