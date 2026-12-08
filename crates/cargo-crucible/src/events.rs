//! The live event stream (D-034): PHP Crucible's envelope, one line per event,
//! written while the run happens from the events the live view also reads.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::progress::Event;
use crate::report::Outcome;

/// How a target renders the stream: NDJSON, `seq event`, or that plus the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rendering {
    Json,
    Text,
    Verbose,
}

/// The time each event is stamped with; a test passes a fixed one.
pub type Clock = Box<dyn FnMut() -> SystemTime + Send>;

/// The one writer: it stamps `seq` and writes every target as each event happens.
pub struct EventLog {
    targets: Vec<(Rendering, Box<dyn Write + Send>)>,
    clock: Clock,
    /// `--reproducible` (D-041): every event's `ts`, while durations stay the clock's.
    stamp: Option<SystemTime>,
    seq: u64,
    started: Option<SystemTime>,
    passed: usize,
    failed: usize,
    skipped: usize,
    /// The readers of the same events (D-049), and the last event's time.
    readers: Vec<Box<dyn crate::readers::Reader>>,
    last: SystemTime,
}

impl EventLog {
    pub fn new(targets: Vec<(Rendering, Box<dyn Write + Send>)>, clock: Clock) -> Self {
        Self {
            targets,
            clock,
            stamp: None,
            seq: 0,
            started: None,
            passed: 0,
            failed: 0,
            skipped: 0,
            readers: Vec::new(),
            last: UNIX_EPOCH,
        }
    }

    /// Close every target and reader: a plugin's input closes and Crucible
    /// waits for it (D-050).
    pub fn close(&mut self) {
        self.targets.clear();
        self.readers.clear();
    }

    /// Readers fed the same events as the targets (D-049).
    pub fn with_readers(mut self, readers: Vec<Box<dyn crate::readers::Reader>>) -> Self {
        self.readers = readers;
        self
    }

    /// Stamp every event at `stamp` instead of the clock's time (D-041).
    pub fn with_stamp(mut self, stamp: Option<SystemTime>) -> Self {
        self.stamp = stamp;
        self
    }

    /// `run:start`, the first event.
    pub fn start(&mut self, crucible: &str) {
        self.emit("run:start", vec![("crucible", Value::from(crucible))]);
        for reader in &mut self.readers {
            reader.start(self.last, crucible);
        }
    }

    /// The events Crucible observes: tests and steps.
    pub fn observe(&mut self, event: &Event) {
        match event {
            Event::TestFinished { name, outcome } => {
                match outcome {
                    Outcome::Passed => self.passed += 1,
                    Outcome::Failed | Outcome::Error | Outcome::Missing => self.failed += 1,
                    Outcome::Skipped => self.skipped += 1,
                }
                self.emit(
                    "test:finish",
                    vec![
                        ("id", Value::from(name.as_str())),
                        ("outcome", Value::from(word(*outcome))),
                    ],
                );
                for reader in &mut self.readers {
                    reader.test(self.last, name, *outcome);
                }
            }
            Event::Step(step) => {
                let mut payload = vec![
                    ("name", Value::from(step.name.as_str())),
                    ("outcome", Value::from(word(step.outcome))),
                    ("duration", Value::from(step.duration_ms as f64 / 1000.0)),
                ];
                if let Some(detail) = &step.detail {
                    payload.push(("reason", Value::from(detail.as_str())));
                }
                self.emit("step:finish", payload);
                for reader in &mut self.readers {
                    reader.step(step);
                }
            }
            Event::Phase(_)
            | Event::Selection(_)
            | Event::Executor(_)
            | Event::SuiteStarted { .. } => {}
        }
    }

    /// `run:finish`, the last event.
    pub fn finish(&mut self) {
        let counts = serde_json::json!({
            "pass": self.passed,
            "fail": self.failed,
            "skip": self.skipped,
        });
        let started = self.started;
        self.emit_with("run:finish", |now| {
            let duration = started
                .and_then(|started| now.duration_since(started).ok())
                .unwrap_or_default()
                .as_secs_f64();
            vec![("duration", Value::from(duration)), ("counts", counts)]
        });
        let seconds = started
            .and_then(|started| self.last.duration_since(started).ok())
            .unwrap_or_default()
            .as_secs_f64();
        for reader in &mut self.readers {
            reader.finish(self.last, seconds);
        }
    }

    fn emit(&mut self, name: &str, payload: Vec<(&str, Value)>) {
        self.emit_with(name, |_| payload);
    }

    /// Stamp the next event and write it to every target; a target that
    /// fails to write does not stop the run.
    fn emit_with<'a>(
        &mut self,
        name: &str,
        payload: impl FnOnce(SystemTime) -> Vec<(&'a str, Value)>,
    ) {
        let now = (self.clock)();
        self.started.get_or_insert(now);
        self.seq += 1;
        let payload = payload(now);
        let ts = timestamp(self.stamp.unwrap_or(now));
        self.last = self.stamp.unwrap_or(now);

        for (rendering, target) in &mut self.targets {
            let line = render(*rendering, self.seq, name, &ts, &payload);
            let _ = target.write_all(line.as_bytes());
            let _ = target.flush();
        }
    }
}

/// PHP's outcome words.
fn word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Passed => "pass",
        Outcome::Failed => "fail",
        Outcome::Skipped => "skip",
        Outcome::Error => "error",
        Outcome::Missing => "missing",
    }
}

fn render(
    rendering: Rendering,
    seq: u64,
    name: &str,
    ts: &str,
    payload: &[(&str, Value)],
) -> String {
    match rendering {
        Rendering::Json => {
            // The envelope's field order is PHP's, so the line is built in order.
            let mut line = format!(
                "{{\"ver\":1,\"event\":{},\"ts\":{},\"seq\":{seq}",
                Value::from(name),
                Value::from(ts)
            );
            for (key, value) in payload {
                line.push_str(&format!(",{}:{value}", Value::from(*key)));
            }
            line.push_str("}\n");
            line
        }
        Rendering::Text => format!("{seq} {name}\n"),
        Rendering::Verbose => {
            let mut line = format!("{seq} {name}");
            for (key, value) in payload {
                line.push_str(&format!(" {key}={}", scalar(value)));
            }
            line.push('\n');
            line
        }
    }
}

/// A payload value as PHP's text writer prints it: a list or map as `[n]`.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() => float.to_string(),
            _ => number.to_string(),
        },
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        Value::Array(items) => format!("[{}]", items.len()),
        Value::Object(fields) => format!("[{}]", fields.len()),
    }
}

/// RFC 3339 in UTC with microseconds and PHP's `+00:00` offset.
pub fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs();
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(days as i64);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}+00:00",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60,
        since.subsec_micros()
    )
}

/// The proleptic Gregorian date of a day count since 1970-01-01.
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = (of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::report::Step;

    /// 2026-12-08T10:00:00.123456Z
    fn base() -> SystemTime {
        UNIX_EPOCH + Duration::new(1_796_724_000, 123_456_000)
    }

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("buffer").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("buffer").clone()).expect("utf-8")
        }
    }

    /// A run of three tests and one failed step, each event 1 ms after the last.
    fn run(rendering: Rendering) -> String {
        run_stamped(rendering, None)
    }

    fn run_stamped(rendering: Rendering, stamp: Option<SystemTime>) -> String {
        let buffer = Buffer::default();
        let mut tick = 0;
        let clock: Clock = Box::new(move || {
            let time = base() + Duration::from_millis(tick);
            tick += 1;
            time
        });
        let mut log =
            EventLog::new(vec![(rendering, Box::new(buffer.clone()))], clock).with_stamp(stamp);

        log.start("9.9.9");
        log.observe(&Event::SuiteStarted { total: 3 });
        for (name, outcome) in [
            ("tests::adds", Outcome::Passed),
            ("tests::fails", Outcome::Failed),
            ("tests::later", Outcome::Skipped),
        ] {
            log.observe(&Event::TestFinished {
                name: name.to_string(),
                outcome,
            });
        }
        log.observe(&Event::Step(Step::failed(
            "tests",
            Some(101),
            "a \"quoted\" /path",
            1500,
        )));
        log.observe(&Event::Step(Step::passed("doctests", Some(0), 0)));
        log.finish();

        buffer.text()
    }

    #[test]
    fn a_stamped_stream_carries_one_time_and_real_durations() {
        let stream = run_stamped(
            Rendering::Json,
            Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        );
        let lines = stream.lines().collect::<Vec<_>>();

        assert_eq!(7, lines.len());
        for line in &lines {
            assert!(
                line.contains(r#""ts":"2023-11-14T22:13:20.000000+00:00""#),
                "{line}"
            );
        }
        assert!(lines[4].contains(r#""duration":1.5"#), "{}", lines[4]);
        assert!(lines[6].contains(r#""duration":0.006"#), "{}", lines[6]);
    }

    #[test]
    fn the_ndjson_stream_is_byte_exact() {
        let expected = [
            r#"{"ver":1,"event":"run:start","ts":"2026-12-08T10:00:00.123456+00:00","seq":1,"crucible":"9.9.9"}"#,
            r#"{"ver":1,"event":"test:finish","ts":"2026-12-08T10:00:00.124456+00:00","seq":2,"id":"tests::adds","outcome":"pass"}"#,
            r#"{"ver":1,"event":"test:finish","ts":"2026-12-08T10:00:00.125456+00:00","seq":3,"id":"tests::fails","outcome":"fail"}"#,
            r#"{"ver":1,"event":"test:finish","ts":"2026-12-08T10:00:00.126456+00:00","seq":4,"id":"tests::later","outcome":"skip"}"#,
            r#"{"ver":1,"event":"step:finish","ts":"2026-12-08T10:00:00.127456+00:00","seq":5,"name":"tests","outcome":"fail","duration":1.5,"reason":"a \"quoted\" /path"}"#,
            r#"{"ver":1,"event":"step:finish","ts":"2026-12-08T10:00:00.128456+00:00","seq":6,"name":"doctests","outcome":"pass","duration":0.0}"#,
            r#"{"ver":1,"event":"run:finish","ts":"2026-12-08T10:00:00.129456+00:00","seq":7,"duration":0.006,"counts":{"pass":1,"fail":1,"skip":1}}"#,
        ]
        .map(|line| format!("{line}\n"))
        .concat();

        assert_eq!(expected, run(Rendering::Json));
    }

    #[test]
    fn the_text_renderings_are_seq_and_name_then_the_payload() {
        assert_eq!(
            "1 run:start\n2 test:finish\n3 test:finish\n4 test:finish\n5 step:finish\n\
             6 step:finish\n7 run:finish\n",
            run(Rendering::Text)
        );
        assert_eq!(
            "1 run:start crucible=9.9.9\n\
             2 test:finish id=tests::adds outcome=pass\n\
             3 test:finish id=tests::fails outcome=fail\n\
             4 test:finish id=tests::later outcome=skip\n\
             5 step:finish name=tests outcome=fail duration=1.5 reason=a \"quoted\" /path\n\
             6 step:finish name=doctests outcome=pass duration=0\n\
             7 run:finish duration=0.006 counts=[3]\n",
            run(Rendering::Verbose)
        );
    }

    #[test]
    fn timestamps_are_utc_with_microseconds() {
        assert_eq!("1970-01-01T00:00:00.000000+00:00", timestamp(UNIX_EPOCH));
        assert_eq!(
            "2000-02-29T00:00:00.500000+00:00",
            timestamp(UNIX_EPOCH + Duration::from_millis(951_782_400_500))
        );
        assert_eq!("2026-12-08T10:00:00.123456+00:00", timestamp(base()));
    }
}
