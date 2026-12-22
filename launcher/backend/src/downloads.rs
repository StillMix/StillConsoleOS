use crate::vdf::{self, Object, Value};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Mutex, time::Instant};

pub(crate) type Samples = HashMap<u32, (u64, u64, Instant)>;

#[derive(Clone, Debug, Serialize)]
pub struct Download {
    pub status: &'static str,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub percent: Option<f64>,
    pub bytes_per_second: Option<f64>,
    pub seconds_remaining: Option<u64>,
    pub limitation: &'static str,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct LiveItem {
    pub appid: u32,
    pub active: Option<bool>,
    pub paused: Option<bool>,
    pub completed: Option<bool>,
    pub queue_index: Option<i32>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: Option<f64>,
    pub seconds_remaining: Option<u64>,
    #[serde(default)]
    pub progress_entries: Vec<LiveProgress>,
}
#[derive(Deserialize, Serialize)]
pub(crate) struct LiveProgress {
    pub index: usize,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub seconds_remaining: Option<u64>,
}
pub(crate) fn live_bytes(item:&LiveItem,manifest:Option<&Download>) -> (Option<u64>,Option<u64>,Option<u64>,&'static str) {
    if let Some((done,total))=item.downloaded_bytes.zip(item.total_bytes).filter(|(done,total)| *total>0 && done<=total) {
        return (Some(done),Some(total),None,"native");
    }
    if let Some(total)=manifest.and_then(|data|data.total_bytes).filter(|bytes|*bytes>0) {
        let matches:Vec<_>=item.progress_entries.iter().filter(|entry|entry.total_bytes==Some(total) && entry.downloaded_bytes.is_some_and(|done|done<=total)).collect();
        if let Some(first)=matches.first() {
            // No positional guesses: only a unique byte value matching this
            // AppID's real network total can supply the native counter.
            if matches.iter().all(|entry|entry.downloaded_bytes==first.downloaded_bytes) {
                let eta=matches.iter().all(|entry|entry.seconds_remaining==first.seconds_remaining).then_some(first.seconds_remaining).flatten();
                return (first.downloaded_bytes,Some(total),eta,"progress_total_match");
            }
        }
    }
    if let Some(data)=manifest {
        return (data.downloaded_bytes,data.total_bytes,None,"appmanifest");
    }
    (item.downloaded_bytes,item.total_bytes.filter(|bytes|*bytes>0),None,"unavailable")
}
pub(crate) fn from_live(item: &LiveItem, installed: bool, installing: bool, manifest:Option<&Download>) -> Option<Download> {
    if item.completed == Some(true) && (installed || !installing) { return None; }
    let (done,total,eta,source)=live_bytes(item,manifest);
    let unfinished = done.zip(total).is_some_and(|(done,total)| done < total);
    let paused = item.paused == Some(true) || (item.active == Some(false) && item.queue_index == Some(-1) && (unfinished || installing));
    let queued = item.queue_index.is_some_and(|index| index >= 0);
    if item.active != Some(true) && !paused && !queued && !(installing && item.completed == Some(true)) { return None; }
    let percent = done.zip(total).filter(|(done,total)| done <= total).map(|(done,total)| done as f64 / total as f64 * 100.0);
    Some(Download {
        status: if paused {"Приостановлено"} else if item.completed == Some(true) {"Установка / проверка"} else if item.active == Some(true) {"Скачивание"} else {"В очереди"},
        downloaded_bytes:done, total_bytes:total, percent,
        bytes_per_second:if paused {None} else {item.bytes_per_second},
        seconds_remaining:if paused {None} else {item.seconds_remaining.or(eta)},
        limitation:if done.is_none() || total.is_none() {"Steam не предоставил счётчики загрузки."} else if source=="appmanifest" {"Счётчики байтов из манифеста Steam обновляются с задержкой."} else {""},
    })
}

pub(crate) fn from_manifest(
    id: u32,
    state: &Object,
    flags: u32,
    installed: bool,
    samples: &Mutex<Samples>,
) -> Option<Download> {
    let number = |name| {
        vdf::field(state, name)
            .and_then(Value::text)
            .and_then(|value| value.parse::<u64>().ok())
    };
    let done = number("BytesDownloaded");
    let total = number("BytesToDownload").filter(|value| *value > 0);
    let active =
        flags & (8 | 256 | 512 | 1024) != 0 || (!installed && done.is_some_and(|bytes| bytes > 0));
    if !active {
        samples.lock().unwrap().remove(&id);
        return None;
    }
    let paused = flags & 512 != 0;
    let status = if paused {
        "Приостановлено"
    } else if flags & 8 != 0 && flags & 256 == 0 {
        "В очереди"
    } else if total.zip(done).is_some_and(|(total, done)| done >= total) {
        "Установка / проверка"
    } else if flags & 256 != 0 {
        "Скачивание"
    } else {
        "Подготовка Steam"
    };
    let percent = done
        .zip(total)
        .filter(|(done, total)| done <= total)
        .map(|(done, total)| done as f64 / total as f64 * 100.0);
    let now = Instant::now();
    let mut samples = samples.lock().unwrap();
    let rate = if let (Some(done), Some(total)) = (done, total) {
        let previous = samples.get(&id).copied();
        // Keep the time of the last changed counter, not the last UI poll.
        if previous
            .is_none_or(|(bytes, previous_total, _)| bytes != done || previous_total != total)
        {
            samples.insert(id, (done, total, now));
        }
        previous.and_then(|(previous, previous_total, time)| {
            let seconds = now.duration_since(time).as_secs_f64();
            (!paused
                && done > previous
                && total == previous_total
                && (0.25..=120.0).contains(&seconds))
            .then(|| (done - previous) as f64 / seconds)
        })
    } else {
        None
    };
    let remaining = rate
        .zip(done.zip(total))
        .filter(|(_, (done, total))| done < total)
        .map(|(rate, (done, total))| ((total - done) as f64 / rate).ceil() as u64);
    Some(Download {
        status,
        downloaded_bytes: done,
        total_bytes: total,
        percent,
        bytes_per_second: rate,
        seconds_remaining: remaining,
        limitation: "Счётчики из манифеста Steam обновляются с задержкой. Скорость и время рассчитываются по их изменениям; если новых данных нет, значения недоступны.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_counters_percent_pause_and_missing_data() {
        let samples = Mutex::new(Samples::new());
        let data = vdf::parse("BytesDownloaded 250 BytesToDownload 1000").unwrap();
        let progress = from_manifest(42, &data, 256, false, &samples).unwrap();
        assert_eq!(progress.percent, Some(25.0));
        assert!(progress.bytes_per_second.is_none());
        let progress = from_manifest(42, &vec![], 1026, false, &samples).unwrap();
        assert!(progress.percent.is_none());
        assert!(progress.total_bytes.is_none());
        assert_eq!(
            from_manifest(42, &data, 512, false, &samples)
                .unwrap()
                .status,
            "Приостановлено"
        );
        assert!(from_manifest(42, &data, 4, true, &samples).is_none());
    }
    #[test]
    fn rate_uses_counter_delta_not_a_timer_simulation() {
        let samples = Mutex::new(Samples::from([(
            42,
            (
                250,
                1000,
                Instant::now() - std::time::Duration::from_secs(2),
            ),
        )]));
        let data = vdf::parse("BytesDownloaded 500 BytesToDownload 1000").unwrap();
        let progress = from_manifest(42, &data, 256, false, &samples).unwrap();
        assert!((120.0..130.0).contains(&progress.bytes_per_second.unwrap()));
        assert!(progress.seconds_remaining.is_some());
        assert!(
            from_manifest(42, &data, 256, false, &samples)
                .unwrap()
                .bytes_per_second
                .is_none()
        );
    }
}
