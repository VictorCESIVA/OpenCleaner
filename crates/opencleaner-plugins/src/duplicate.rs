//! Standalone helpers for the duplicate finder.
//!
//! These are public so UI/CLI code (and tests) can reason about grouping
//! without depending on the plugin's internal selection state.

use chrono::{DateTime, Utc};
use opencleaner_core::hash::{compute_hash, compute_partial_hash};
use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// A file candidate for duplicate grouping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub size: i64,
    pub last_write_utc: DateTime<Utc>,
}

fn to_utc(time: std::io::Result<SystemTime>) -> DateTime<Utc> {
    time.map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
}

/// Groups candidates by exact byte size, dropping singleton groups.
pub fn group_by_size(candidates: Vec<Candidate>) -> HashMap<i64, Vec<Candidate>> {
    let mut groups: HashMap<i64, Vec<Candidate>> = HashMap::new();
    for candidate in candidates {
        groups.entry(candidate.size).or_default().push(candidate);
    }
    groups.retain(|_, members| members.len() > 1);
    groups
}

/// Buckets one same-size group by the cheap partial hash (first + last 4 KiB).
pub fn group_by_partial_hash(group: &[Candidate]) -> HashMap<String, Vec<Candidate>> {
    let mut buckets: HashMap<String, Vec<Candidate>> = HashMap::new();
    for candidate in group {
        if let Ok(hash) = compute_partial_hash(&candidate.path) {
            buckets.entry(hash).or_default().push(candidate.clone());
        }
    }
    buckets
}

/// Returns only candidates whose partial-hash bucket contains more than one
/// file across every same-size group.
pub fn partial_suspects(size_groups: &HashMap<i64, Vec<Candidate>>) -> Vec<Candidate> {
    let mut suspects = Vec::new();
    for group in size_groups.values() {
        for bucket in group_by_partial_hash(group).into_values() {
            if bucket.len() > 1 {
                suspects.extend(bucket);
            }
        }
    }
    suspects
}

/// Computes full SHA-256 hashes with at most `threads` workers and keeps only
/// candidates whose size and last-write time survived hashing unchanged.
pub fn group_by_full_hash(
    suspects: Vec<Candidate>,
    threads: usize,
) -> HashMap<String, Vec<Candidate>> {
    if suspects.is_empty() {
        return HashMap::new();
    }
    let confirmed: Arc<Mutex<HashMap<String, Vec<Candidate>>>> =
        Arc::new(Mutex::new(HashMap::new()));

    let process = |candidate: &Candidate| {
        let Ok(hash) = compute_hash(&candidate.path) else {
            return;
        };
        let Ok(metadata) = fs::metadata(&candidate.path) else {
            return;
        };
        if metadata.len() as i64 == candidate.size
            && to_utc(metadata.modified()) == candidate.last_write_utc
        {
            if let Ok(mut groups) = confirmed.lock() {
                groups.entry(hash).or_default().push(candidate.clone());
            }
        }
    };

    if threads > 1 {
        match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
            Ok(pool) => {
                use rayon::prelude::*;
                pool.install(|| suspects.par_iter().for_each(process));
            }
            Err(_) => suspects.iter().for_each(process),
        }
    } else {
        suspects.iter().for_each(process);
    }

    confirmed
        .lock()
        .map(|groups| groups.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_size_based_and_drop_singletons() {
        let now = Utc::now();
        let candidates = vec![
            Candidate {
                path: "a".into(),
                size: 10,
                last_write_utc: now,
            },
            Candidate {
                path: "b".into(),
                size: 10,
                last_write_utc: now,
            },
            Candidate {
                path: "c".into(),
                size: 20,
                last_write_utc: now,
            },
        ];
        let groups = group_by_size(candidates);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[&10].len(), 2);
    }
}
