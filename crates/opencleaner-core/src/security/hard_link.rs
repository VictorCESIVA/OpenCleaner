//! Hard-link inspection used by the duplicate finder and secure deletion.

/// Returns the number of hard links, or -1 when unknown (conservative).
pub fn count_hard_links(path: &str) -> i32 {
    crate::platform::hard_link_count(path)
}

/// True only when the file has exactly one link. Files with multiple hard
/// links are never proposed for deletion (removing one name frees nothing).
pub fn has_single_link(path: &str) -> bool {
    count_hard_links(path) == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_unknown() {
        assert_eq!(count_hard_links("C:\\definitely-missing-oc-file"), -1);
        assert!(!has_single_link("C:\\definitely-missing-oc-file"));
    }
}
