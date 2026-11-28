pub const WANTED_OPEN_FILES: libc::rlim_t = 65_536;

pub fn raised_soft_limit(soft: libc::rlim_t, hard: libc::rlim_t) -> Option<libc::rlim_t> {
    let target = WANTED_OPEN_FILES.min(hard);
    (target > soft).then_some(target)
}

pub fn raise_before_any_window() {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: limit is a valid, writable rlimit for the call to fill.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    let Some(soft) = raised_soft_limit(limit.rlim_cur, limit.rlim_max) else {
        return;
    };
    let raised = libc::rlimit {
        rlim_cur: soft,
        rlim_max: limit.rlim_max,
    };
    // SAFETY: raised is a valid rlimit that outlives the call, and its soft value never exceeds the hard one.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raised) } != 0 {
        tracing::warn!(
            "could not raise the open files limit from {} to {soft}",
            limit.rlim_cur
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raises_the_usual_desktop_limit() {
        assert_eq!(raised_soft_limit(1024, 524_288), Some(WANTED_OPEN_FILES));
    }

    #[test]
    fn stops_at_the_hard_limit() {
        assert_eq!(raised_soft_limit(1024, 4096), Some(4096));
    }

    #[test]
    fn copes_with_an_unlimited_hard_limit() {
        assert_eq!(
            raised_soft_limit(1024, libc::RLIM_INFINITY),
            Some(WANTED_OPEN_FILES)
        );
    }

    #[test]
    fn never_lowers_a_limit_someone_already_raised() {
        assert_eq!(raised_soft_limit(1_048_576, 1_048_576), None);
        assert_eq!(raised_soft_limit(WANTED_OPEN_FILES, 524_288), None);
        assert_eq!(raised_soft_limit(4096, 4096), None);
    }
}
