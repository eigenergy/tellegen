//! Use separate right-hand sides per native worker and merge in input order.

use rayon::prelude::*;

use super::FactorCache;
use crate::contingency::list::ResolvedCase;
use crate::contingency::report::{ScreenChunk, ScreenOptions, ScreenPoint};

impl FactorCache {
    fn parallel(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        cases: Option<&[ResolvedCase]>,
        chunk: usize,
    ) -> ScreenChunk {
        let total = cases.map_or_else(|| self.total(), <[ResolvedCase]>::len);
        if total == 0 {
            return match cases {
                Some(rows) => self.screen_cases_all(point, opts, rows),
                None => self.screen_all(point, opts),
            };
        }
        let items = 8 * rayon::current_num_threads().max(1);
        let width = chunk.max(1).max(total.div_ceil(items));
        let chunks = (0..total.div_ceil(width))
            .into_par_iter()
            .map_init(
                || self.workspace(opts.block),
                |work, i| {
                    let start = i * width;
                    let mut out = ScreenChunk::empty(self.m, total);
                    self.batch(
                        point,
                        opts,
                        cases,
                        start..start.saturating_add(width),
                        work,
                        &mut out,
                    );
                    out
                },
            )
            .collect();
        ScreenChunk::concat(chunks)
    }

    pub(crate) fn screen_all_parallel(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        chunk: usize,
    ) -> ScreenChunk {
        self.parallel(point, opts, None, chunk)
    }

    pub(crate) fn screen_cases_parallel(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        cases: &[ResolvedCase],
        chunk: usize,
    ) -> ScreenChunk {
        self.parallel(point, opts, Some(cases), chunk)
    }
}
