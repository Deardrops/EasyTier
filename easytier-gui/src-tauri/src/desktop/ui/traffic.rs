use super::*;
use easytier::proto::api::manage::NetworkInstanceRunningInfo;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Traffic {
    network: Option<Uuid>,
    baseline: Option<Instant>,
    counters: HashMap<String, [u64; 2]>,
    history: VecDeque<[f64; 2]>,
}
fn rates(
    old: &HashMap<String, [u64; 2]>,
    new: &HashMap<String, [u64; 2]>,
    elapsed: Duration,
) -> [f64; 2] {
    let mut total = [0.; 2];
    for (id, values) in new {
        if let Some(before) = old.get(id) {
            for i in 0..2 {
                total[i] += values[i].saturating_sub(before[i]) as f64 / elapsed.as_secs_f64();
            }
        }
    }
    total
}
fn counters(info: &NetworkInstanceRunningInfo) -> HashMap<String, [u64; 2]> {
    info.peers
        .iter()
        .flat_map(|p| &p.conns)
        .filter_map(|c| {
            let stats = c.stats.as_ref()?;
            Some((c.conn_id.clone(), [stats.tx_bytes, stats.rx_bytes]))
        })
        .collect()
}
impl Traffic {
    pub fn sample(&mut self, current: Option<&Network>) {
        let Some((id, info)) = current.and_then(|n| n.info.as_ref().map(|info| (n.id, info)))
        else {
            *self = Self::default();
            return;
        };
        if self.network != Some(id) {
            *self = Self {
                network: Some(id),
                ..Default::default()
            };
        }
        let now = Instant::now();
        let elapsed = self.baseline.map(|t| now.duration_since(t));
        if elapsed.is_some_and(|d| d < Duration::from_secs(1)) {
            return;
        }
        let next = counters(info);
        if let Some(elapsed) = elapsed {
            if self.history.len() == 120 {
                self.history.pop_front();
            }
            self.history
                .push_back(rates(&self.counters, &next, elapsed));
        }
        self.baseline = Some(now);
        self.counters = next;
    }
    pub fn chart(&self, cx: &App) -> Div {
        let history = self.history.clone();
        let latest = history.back().copied().unwrap_or_default();
        let peak = history.iter().flatten().copied().fold(0., f64::max);
        let colors = [cx.theme().success, cx.theme().primary];
        v_flex()
            .gap_1()
            .child(
                flow()
                    .children(
                        [tr("上传", "Upload"), tr("下载", "Download")]
                            .into_iter()
                            .enumerate()
                            .map(|(i, label)| {
                                h_flex().gap_1().child(dot(colors[i])).child(format!(
                                    "{label}  {}/s",
                                    overview::bytes(latest[i] as u64)
                                ))
                            }),
                    )
                    .child(div().flex_1())
                    .child(caption(format!(
                        "{}  {}/s",
                        tr("峰值", "Peak"),
                        overview::bytes(peak as u64)
                    ))),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let width = bounds.size.width;
                        let height = bounds.size.height - px(4.);
                        for i in 0..=3 {
                            window.paint_quad(fill(
                                Bounds::new(
                                    bounds.origin
                                        + point(px(0.), px(2.) + height * (i as f32 / 3.)),
                                    size(width, px(1.)),
                                ),
                                cx.theme().border,
                            ));
                        }
                        for (i, color) in colors.iter().enumerate() {
                            let mut path = PathBuilder::stroke(px(2.));
                            for (idx, sample) in history.iter().enumerate() {
                                let pos = bounds.origin
                                    + point(
                                        width * (1. - (history.len() - 1 - idx) as f32 / 119.),
                                        px(2.) + height * (1. - (sample[i] / peak.max(1.)) as f32),
                                    );
                                if idx == 0 {
                                    path.move_to(pos);
                                } else {
                                    path.line_to(pos);
                                }
                            }
                            if history.len() > 1
                                && let Ok(line) = path.build()
                            {
                                window.paint_path(line, *color);
                            }
                        }
                    },
                )
                .h(px(78.))
                .w_full(),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::{Duration, HashMap, rates};
    #[test]
    fn counter_resets_and_churn_do_not_spike() {
        let before = HashMap::from([("a".into(), [90, 500]), ("gone".into(), [100, 100])]);
        let after = HashMap::from([("a".into(), [140, 40]), ("new".into(), [90000, 90000])]);
        assert_eq!(
            rates(&before, &after, Duration::from_millis(2500)),
            [20., 0.]
        );
    }
}
