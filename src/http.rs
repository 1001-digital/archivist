use std::time::Duration;
use ureq::{config::ConfigBuilder, typestate::AgentScope};

// ureq tries resolved addresses in order. A stalled route should consume only
// part of the connection budget, even when the download can take minutes.
const SETUP_TIMEOUT: Duration = Duration::from_secs(5);

pub fn config(total: Duration) -> ConfigBuilder<AgentScope> {
    ureq::Agent::config_builder()
        .timeout_resolve(Some(SETUP_TIMEOUT))
        .timeout_connect(Some(SETUP_TIMEOUT))
        .timeout_global(Some(total))
        .max_redirects(0)
}

// Direct connections keep local RPCs and media address checks independent
// of environment proxies. The updater keeps ureq’s environment proxy support.
pub fn direct(total: Duration) -> ConfigBuilder<AgentScope> {
    config(total).proxy(None)
}

pub fn direct_client(total: Duration) -> ureq::Agent {
    direct(total).build().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_limits_are_independent_of_transfer_deadlines() {
        let update = config(Duration::from_secs(300)).build();
        let sync = direct(Duration::from_secs(35)).build();
        assert!(sync.proxy().is_none());
        for (config, seconds) in [(update, 300), (sync, 35)] {
            let timeouts = config.timeouts();
            assert_eq!(timeouts.resolve, Some(Duration::from_secs(5)));
            assert_eq!(timeouts.connect, Some(Duration::from_secs(5)));
            assert_eq!(timeouts.global, Some(Duration::from_secs(seconds)));
            assert_eq!(config.max_redirects(), 0);
        }
    }
}
