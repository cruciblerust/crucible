//! The live event stream: one JSON object per line, each starting with the
//! envelope the rules name (`ver`, `event`, `ts`, `seq`), then its own
//! payload.
//!
//! A [`Writer`] stamps each event with the stream's next sequence number and
//! the clock's time, and refuses an event the rules do not name, so a typo
//! never reaches a reader. [`Frame::parse`] reads one line back.

use std::fmt;
use std::io::{self, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use crucible_rules::rules;
use serde_json::{Map, Value};

/// An event's own fields, in the order they are written.
pub type Payload = Vec<(&'static str, Value)>;

/// The time each event is stamped with; a test passes a fixed one.
pub type Clock = Box<dyn FnMut() -> SystemTime + Send>;

/// Writes events to `out`, one line each, numbered from 1 without a gap.
pub struct Writer<W: Write> {
    out: W,
    clock: Clock,
    seq: u64,
}

impl<W: Write> Writer<W> {
    /// A writer stamping events with the system clock.
    pub fn new(out: W) -> Self {
        Self::with_clock(out, Box::new(SystemTime::now))
    }

    pub fn with_clock(out: W, clock: Clock) -> Self {
        Self { out, clock, seq: 0 }
    }

    /// Writes the event `name` with `payload` and returns the line written,
    /// without its newline. An event the rules do not name, or a payload
    /// field that repeats an envelope field, is refused and nothing is
    /// written: the sequence stays gapless.
    ///
    /// The payload is a [`Payload`], or a read [`Frame`]'s own fields when a
    /// stream is passed on.
    pub fn emit<K: AsRef<str>>(
        &mut self,
        name: &str,
        payload: impl IntoIterator<Item = (K, Value)>,
    ) -> io::Result<String> {
        let payload: Vec<(K, Value)> = payload.into_iter().collect();
        let seq = self.seq + 1;
        let ts = timestamp((self.clock)());
        let line = line(seq, name, &ts, &payload)?;

        self.out.write_all(line.as_bytes())?;
        self.out.write_all(b"\n")?;
        self.out.flush()?;
        self.seq = seq;
        Ok(line)
    }

    /// The writer's output, for a test or a caller that owns it.
    pub fn into_inner(self) -> W {
        self.out
    }
}

/// The line of event `name`, numbered `seq` and stamped `ts`, without its
/// newline: the envelope in the rules' order, then `payload` in its own. An
/// event the rules do not name, or a payload field that repeats an envelope
/// field, is refused. A caller writing several streams at once numbers them
/// itself and asks here for each line.
pub fn line<K: AsRef<str>>(
    seq: u64,
    name: &str,
    ts: &str,
    payload: &[(K, Value)],
) -> io::Result<String> {
    let rules = rules();
    if !rules.events.names.iter().any(|known| known == name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("`{name}` is no event the rules name"),
        ));
    }
    if let Some((field, _)) = payload
        .iter()
        .find(|(field, _)| rules.events.envelope.iter().any(|e| e == field.as_ref()))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "`{}` is an envelope field, not a payload one",
                field.as_ref()
            ),
        ));
    }

    // Built in order, field by field: the envelope comes first on every line.
    let mut line = format!(
        "{{\"ver\":{},\"event\":{},\"ts\":{},\"seq\":{seq}",
        rules.events.version,
        Value::from(name),
        Value::from(ts),
    );
    for (field, value) in payload {
        line.push_str(&format!(",{}:{value}", Value::from(field.as_ref())));
    }
    line.push('}');
    Ok(line)
}

/// One event, as a reader sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub ver: u32,
    pub event: String,
    pub ts: String,
    pub seq: u64,
    /// The event's own fields, by name; their written order is not kept.
    pub payload: Map<String, Value>,
}

/// Why a line is not an event.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError(String);

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

impl Frame {
    /// Reads one line. A line that is not a JSON object, lacks an envelope
    /// field, is another version of the stream, or names an event the rules
    /// do not know, is refused with what is wrong.
    pub fn parse(line: &str) -> Result<Self, ParseError> {
        let fail = |why: String| Err(ParseError(why));
        let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(line) else {
            return fail(format!("not a JSON object: {line}"));
        };
        let rules = rules();

        let Some(ver) = fields.remove("ver").and_then(|v| v.as_u64()) else {
            return fail("no integer `ver`".into());
        };
        if ver != u64::from(rules.events.version) {
            return fail(format!(
                "stream version {ver}, this reader reads {}",
                rules.events.version
            ));
        }
        let Some(Value::String(event)) = fields.remove("event") else {
            return fail("no string `event`".into());
        };
        if !rules.events.names.contains(&event) {
            return fail(format!("`{event}` is no event the rules name"));
        }
        let Some(Value::String(ts)) = fields.remove("ts") else {
            return fail("no string `ts`".into());
        };
        let Some(seq) = fields.remove("seq").and_then(|v| v.as_u64()) else {
            return fail("no integer `seq`".into());
        };

        Ok(Self {
            ver: rules.events.version,
            event,
            ts,
            seq,
            payload: fields,
        })
    }
}

/// `time` as RFC 3339 in UTC with microseconds and a numeric offset:
/// `2026-12-08T10:00:00.124456+00:00`.
pub fn timestamp(time: SystemTime) -> String {
    let micros: i128 = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_micros() as i128,
        Err(before) => -(before.duration().as_micros() as i128),
    };
    const MICROS_PER_DAY: i128 = 86_400_000_000;
    let days = micros.div_euclid(MICROS_PER_DAY) as i64;
    let of_day = micros.rem_euclid(MICROS_PER_DAY);
    let (year, month, day) = civil(days);
    let seconds = of_day / 1_000_000;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}+00:00",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        of_day % 1_000_000,
    )
}

/// The proleptic Gregorian date `days` after 1970-01-01, by Howard
/// Hinnant's `civil_from_days`: years of 400 counted as eras, each year
/// starting in March so the leap day falls last.
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(seconds: u64, micros: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_micros(micros)
    }

    fn fixed(time: SystemTime) -> Clock {
        Box::new(move || time)
    }

    #[test]
    fn timestamps_are_utc_with_microseconds() {
        assert_eq!("1970-01-01T00:00:00.000000+00:00", timestamp(UNIX_EPOCH));
        assert_eq!(
            "2000-02-29T00:00:00.500000+00:00",
            timestamp(at(951_782_400, 500_000))
        );
        assert_eq!(
            "2026-12-08T10:00:00.124456+00:00",
            timestamp(at(1_796_724_000, 124_456))
        );
        assert_eq!(
            "1969-12-31T23:59:59.999999+00:00",
            timestamp(UNIX_EPOCH - Duration::from_micros(1))
        );
    }

    #[test]
    fn each_line_starts_with_the_envelope_and_numbers_from_one() {
        let mut writer = Writer::with_clock(Vec::new(), fixed(at(1_796_724_000, 124_456)));
        writer
            .emit("run:start", vec![("crucible", Value::from("0.1.0"))])
            .unwrap();
        writer
            .emit(
                "test:finish",
                vec![
                    ("id", Value::from("tests/Unit/A.crucible.md::adds")),
                    ("outcome", Value::from("pass")),
                    ("duration", Value::from(0.002)),
                ],
            )
            .unwrap();

        let written = String::from_utf8(writer.into_inner()).unwrap();
        assert_eq!(
            "{\"ver\":1,\"event\":\"run:start\",\"ts\":\"2026-12-08T10:00:00.124456+00:00\",\"seq\":1,\"crucible\":\"0.1.0\"}\n\
             {\"ver\":1,\"event\":\"test:finish\",\"ts\":\"2026-12-08T10:00:00.124456+00:00\",\"seq\":2,\"id\":\"tests/Unit/A.crucible.md::adds\",\"outcome\":\"pass\",\"duration\":0.002}\n",
            written
        );
    }

    #[test]
    fn an_unknown_event_is_refused_and_leaves_no_gap() {
        let mut writer = Writer::with_clock(Vec::new(), fixed(UNIX_EPOCH));
        let refused = writer.emit("test:done", Payload::new()).unwrap_err();
        assert_eq!(io::ErrorKind::InvalidInput, refused.kind());
        writer.emit("run:start", Payload::new()).unwrap();

        let line = String::from_utf8(writer.into_inner()).unwrap();
        assert_eq!(1, Frame::parse(line.trim_end()).unwrap().seq);
    }

    #[test]
    fn a_payload_field_may_not_repeat_the_envelope() {
        let mut writer = Writer::with_clock(Vec::new(), fixed(UNIX_EPOCH));
        let refused = writer
            .emit("run:start", vec![("seq", Value::from(9))])
            .unwrap_err();
        assert_eq!(io::ErrorKind::InvalidInput, refused.kind());
        assert!(writer.into_inner().is_empty());
    }

    #[test]
    fn a_written_line_reads_back() {
        let mut writer = Writer::with_clock(Vec::new(), fixed(at(1_796_724_000, 124_456)));
        let line = writer
            .emit("test:start", vec![("id", Value::from("t"))])
            .unwrap();

        let frame = Frame::parse(&line).unwrap();
        assert_eq!("test:start", frame.event);
        assert_eq!("2026-12-08T10:00:00.124456+00:00", frame.ts);
        assert_eq!(1, frame.seq);
        assert_eq!(Some(&Value::from("t")), frame.payload.get("id"));
        assert_eq!(1, frame.payload.len());
    }

    #[test]
    fn a_read_frame_passes_on_with_a_new_number() {
        let line = "{\"ver\":1,\"event\":\"test:finish\",\"ts\":\"t\",\"seq\":7,\"id\":\"a\",\"outcome\":\"pass\"}";
        let frame = Frame::parse(line).unwrap();
        let mut writer = Writer::with_clock(Vec::new(), fixed(UNIX_EPOCH));
        let written = writer.emit(&frame.event, frame.payload.clone()).unwrap();

        let again = Frame::parse(&written).unwrap();
        assert_eq!(1, again.seq);
        assert_eq!(frame.payload, again.payload);
    }

    #[test]
    fn a_reader_refuses_what_is_not_an_event() {
        let refused = |line: &str| Frame::parse(line).unwrap_err().to_string();
        assert!(refused("PHP Warning: x").starts_with("not a JSON object"));
        assert_eq!("no integer `ver`", refused("{\"event\":\"run:start\"}"));
        assert_eq!(
            "stream version 2, this reader reads 1",
            refused("{\"ver\":2,\"event\":\"run:start\",\"ts\":\"t\",\"seq\":1}")
        );
        assert_eq!(
            "`test:done` is no event the rules name",
            refused("{\"ver\":1,\"event\":\"test:done\",\"ts\":\"t\",\"seq\":1}")
        );
        assert_eq!(
            "no integer `seq`",
            refused("{\"ver\":1,\"event\":\"run:start\",\"ts\":\"t\"}")
        );
    }
}
