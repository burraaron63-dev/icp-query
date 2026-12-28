use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

pub struct RateLimit {
    limit: i64,
    window: Duration,
    hits: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
}

impl RateLimit {
    pub fn new(limit: i64, window: Duration) -> Self {
        Self {
            limit,
            window,
            hits: Mutex::default(),
        }
    }

    pub fn allow(&self, ip: IpAddr) -> bool {
        if self.limit <= 0 || self.window.is_zero() {
            return true;
        }
        let mut hits = self.hits.lock().unwrap();
        let now = Instant::now();
        let queue = hits.entry(ip).or_default();
        while queue
            .front()
            .is_some_and(|t| now.duration_since(*t) >= self.window)
        {
            queue.pop_front();
        }
        if queue.len() >= self.limit as usize {
            return false;
        }
        queue.push_back(now);
        true
    }

    pub fn prune(&self) {
        self.hits
            .lock()
            .unwrap()
            .retain(|_, hits| hits.back().is_some_and(|t| t.elapsed() < self.window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn windows_are_per_ip_and_rejections_do_not_consume_slots() {
        let a = Ipv4Addr::LOCALHOST.into();
        let b = Ipv4Addr::UNSPECIFIED.into();
        let limiter = RateLimit::new(2, Duration::from_secs(10));
        assert!(limiter.allow(a));
        assert!(limiter.allow(a));
        assert!(!limiter.allow(a));
        assert!(limiter.allow(b));
        let old = Instant::now() - Duration::from_secs(10);
        limiter.hits.lock().unwrap().get_mut(&a).unwrap()[0] = old;
        limiter.hits.lock().unwrap().get_mut(&b).unwrap()[0] = old;
        limiter.prune();
        assert_eq!(limiter.hits.lock().unwrap().len(), 1);
        assert!(limiter.allow(a));
        assert!(!limiter.allow(a));
    }

    #[test]
    fn nonpositive_limits_disable_tracking() {
        let limiter = RateLimit::new(-1, Duration::from_secs(20));
        assert!(limiter.allow(Ipv4Addr::LOCALHOST.into()));
        assert!(limiter.hits.lock().unwrap().is_empty());
    }
}
