use std::collections::VecDeque;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ServiceId {
    Proxy,
    MariaDb,
    PhpFastCgi,
    Project(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp_ms: u64,
    pub source: ServiceId,
    pub is_stderr: bool,
    pub line: String,
}

impl LogEntry {
    pub fn now(source: ServiceId, is_stderr: bool, line: String) -> Self {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            timestamp_ms,
            source,
            is_stderr,
            line,
        }
    }
}

pub struct LogHub {
    capacity: usize,
    entries: RwLock<VecDeque<LogEntry>>,
    tx: broadcast::Sender<LogEntry>,
}

impl LogHub {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        let (tx, _) = broadcast::channel(cap.max(64));
        Self {
            capacity: cap,
            entries: RwLock::new(VecDeque::with_capacity(cap)),
            tx,
        }
    }

    pub fn push(&self, entry: LogEntry) {
        if let Ok(mut guard) = self.entries.write() {
            if guard.len() >= self.capacity {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
        }
        let _ = self.tx.send(entry);
    }

    pub fn recent(&self, filter: Option<&ServiceId>) -> Vec<LogEntry> {
        let Ok(guard) = self.entries.read() else {
            return Vec::new();
        };
        match filter {
            Some(target) => guard.iter().filter(|e| &e.source == target).cloned().collect(),
            None => guard.iter().cloned().collect(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LogEntry> {
        self.tx.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest_entries_past_capacity_and_filters_by_service() {
        let hub = LogHub::new(3);
        let mut rx = hub.subscribe();

        for i in 1..=4 {
            let source = if i % 2 == 0 {
                ServiceId::MariaDb
            } else {
                ServiceId::PhpFastCgi
            };
            hub.push(LogEntry {
                timestamp_ms: i * 10,
                source,
                is_stderr: false,
                line: format!("line-{i}"),
            });
        }

        let all = hub.recent(None);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].line, "line-2");
        assert_eq!(all[2].line, "line-4");

        let maria_only = hub.recent(Some(&ServiceId::MariaDb));
        assert_eq!(maria_only.len(), 2);
        assert_eq!(maria_only[0].line, "line-2");
        assert_eq!(maria_only[1].line, "line-4");

        assert_eq!(rx.try_recv().unwrap().line, "line-1");
    }
}
