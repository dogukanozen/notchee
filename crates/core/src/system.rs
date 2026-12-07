use crate::content::Rect;
use std::collections::VecDeque;
use std::time::Duration;

pub const SAMPLES: usize = 60;
pub const INTERVAL: Duration = Duration::from_secs(1);

/// `kernel` includes idle time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}

pub fn busy(prev: CpuTimes, now: CpuTimes) -> Option<f32> {
    let idle = now.idle.checked_sub(prev.idle)?;
    let total = now.kernel.checked_sub(prev.kernel)? + now.user.checked_sub(prev.user)?;
    (total > 0).then(|| (1.0 - idle as f32 / total as f32).clamp(0.0, 1.0))
}

#[derive(Clone, Debug, Default)]
pub struct Usage {
    last: Option<CpuTimes>,
    cpu: VecDeque<f32>,
    ram: VecDeque<f32>,
    memory: Option<Memory>,
}

impl Usage {
    pub fn sample(&mut self, times: Option<CpuTimes>, memory: Option<Memory>) {
        if let (Some(prev), Some(now)) = (self.last, times)
            && let Some(b) = busy(prev, now)
        {
            push(&mut self.cpu, b);
        }
        self.last = times;
        if let Some(m) = memory.filter(|m| m.total > 0) {
            push(&mut self.ram, m.used.min(m.total) as f32 / m.total as f32);
            self.memory = Some(m);
        }
    }
    pub fn cpu(&self) -> &VecDeque<f32> {
        &self.cpu
    }
    pub fn ram(&self) -> &VecDeque<f32> {
        &self.ram
    }
    pub fn cpu_text(&self) -> String {
        percent_text(self.cpu.back())
    }
    pub fn ram_percent_text(&self) -> String {
        percent_text(self.ram.back())
    }
    pub fn cpu_average_text(&self) -> String {
        let n = self.cpu.len();
        let average = (n > 0).then(|| self.cpu.iter().sum::<f32>() / n as f32);
        crate::t!("system.average", value = percent_text(average.as_ref()))
    }
    pub fn ram_text(&self) -> (String, String) {
        self.memory.map_or(("—".into(), String::new()), |m| {
            (gigabytes(m.used), crate::t!("system.ram_total", total = gigabytes(m.total)))
        })
    }
}

fn percent_text(share: Option<&f32>) -> String {
    share.map_or("—".into(), |b| crate::i18n::percent((b * 100.0).round() as u32))
}

fn push(values: &mut VecDeque<f32>, v: f32) {
    if values.len() == SAMPLES {
        values.pop_front();
    }
    values.push_back(v);
}

/// 1024^3 bytes per GB, like Task Manager.
pub fn gigabytes(bytes: u64) -> String {
    crate::i18n::decimal(bytes as f64 / (1u64 << 30) as f64, 1)
}

pub fn line(r: Rect, values: &VecDeque<f32>) -> Vec<(f32, f32)> {
    let step = r.width() / (SAMPLES - 1) as f32;
    let n = values.len();
    values
        .iter()
        .enumerate()
        .map(|(i, v)| (r.right - (n - 1 - i) as f32 * step, r.bottom - v.clamp(0.0, 1.0) * r.height()))
        .collect()
}

/// one card: ring with the current value, label and detail beside it, the last minute below.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub card: Rect,
    pub ring: Rect,
    pub label: Rect,
    pub detail: Rect,
    pub graph: Rect,
}

impl Row {
    const PAD: f32 = 14.0;
    pub fn new(card: Rect) -> Self {
        let r = |left, top, width, height| Rect { left, top, right: left + width, bottom: top + height };
        let pad = Self::PAD;
        let ring = r(card.left + pad, card.top + pad, 64.0, 64.0);
        let text = ring.right + 12.0;
        Self {
            card,
            ring,
            label: r(text, ring.top + 12.0, card.right - pad - text, 18.0),
            detail: r(text, ring.top + 32.0, card.right - pad - text, 18.0),
            graph: Rect {
                left: card.left + pad,
                top: ring.bottom + 18.0,
                right: card.right - pad,
                bottom: card.bottom - pad,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(idle: u64, kernel: u64, user: u64) -> CpuTimes {
        CpuTimes { idle, kernel, user }
    }
    #[test]
    fn busy_share_counts_idle_inside_kernel_time() {
        assert_eq!(busy(t(0, 0, 0), t(75, 100, 0)), Some(0.25));
        assert_eq!(busy(t(0, 0, 0), t(50, 60, 40)), Some(0.5));
        assert_eq!(busy(t(10, 10, 10), t(10, 10, 10)), None, "no time passed");
        assert_eq!(busy(t(10, 10, 10), t(5, 20, 20)), None, "a counter went back");
    }
    #[test]
    fn first_reading_is_only_a_baseline_and_history_is_capped() {
        let mut u = Usage::default();
        let m = Memory { used: 8 << 30, total: 16 << 30 };
        u.sample(Some(t(0, 0, 0)), Some(m));
        assert!(u.cpu().is_empty());
        assert_eq!(u.cpu_text(), "—");
        assert_eq!(u.cpu_average_text(), "Avg —");
        assert_eq!(u.ram().len(), 1);
        assert_eq!(u.ram_text(), ("8.0".to_string(), " / 16.0 GB".to_string()));
        for i in 1..=70u64 {
            u.sample(Some(t(i * 70, i * 100, 0)), Some(m));
        }
        assert_eq!(u.cpu().len(), SAMPLES);
        assert_eq!(u.ram().len(), SAMPLES);
        assert_eq!(u.cpu_text(), "30%");
        assert_eq!(u.ram_percent_text(), "50%");
        assert_eq!(u.cpu_average_text(), "Avg 30%");
        u.sample(None, None);
        u.sample(Some(t(0, 0, 0)), None);
        assert_eq!(u.cpu().len(), SAMPLES, "a failed read only skips a point");
    }
    #[test]
    fn newest_point_sits_on_the_right_edge() {
        let r = Rect { left: 0.0, top: 0.0, right: 59.0, bottom: 10.0 };
        let values: VecDeque<f32> = [0.0, 0.5, 1.0].into();
        assert_eq!(line(r, &values), [(57.0, 10.0), (58.0, 5.0), (59.0, 0.0)]);
        assert!(line(r, &VecDeque::new()).is_empty());
        assert_eq!(gigabytes(15_728_640_000), "14.6");
    }
    #[test]
    fn card_keeps_ring_text_and_graph_apart() {
        let row = Row::new(Rect { left: 0.0, top: 0.0, right: 214.0, bottom: 184.0 });
        assert!(row.ring.bottom <= row.graph.top, "graph sits under the ring");
        assert!(row.ring.right < row.label.left && row.label.bottom <= row.detail.top);
        assert!(row.detail.right <= row.card.right && row.graph.bottom < row.card.bottom);
    }
}
