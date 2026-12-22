//! The stats page's recap, computed from the dated history only while the page is open.

use mediadrop_core::wrapped::{Limits, Period, Wrapped};

use super::*;

pub struct Recap {
    /// Stats version and period it was computed for.
    version: u64,
    pub periods: Vec<Period>,
    pub wrapped: Wrapped,
}

impl App {
    /// The recap of the chosen period (the current year first), recomputed when the stats changed.
    pub fn recap(&mut self) -> Option<&Recap> {
        let want = self.stats_period.clone();
        let fresh = self.recap.as_ref().is_some_and(|r| {
            r.version == self.stats_version && want.as_deref().is_none_or(|id| r.wrapped.period.id == id)
        });
        if !fresh {
            let events = self.stats.all_listens();
            let zone = chrono::Local;
            let periods = Period::list(&events, now_ms(), &zone);
            let period = want.as_deref().and_then(|id| periods.iter().find(|p| p.id == id)).unwrap_or(&periods[0]).clone();
            let lib = self.lib.clone();
            let base_ms = self.stats.data.months.values().sum();
            let wrapped = Wrapped::compute(
                &events,
                &period,
                &zone,
                &|k| lib.first_of(k),
                &self.stats.data.songs,
                base_ms,
                Limits::default(),
            );
            self.recap = Some(Recap { version: self.stats_version, periods, wrapped });
        }
        self.recap.as_ref()
    }

    pub fn select_stats_period(&mut self, id: &str) {
        self.stats_period = Some(id.to_string());
    }
}
