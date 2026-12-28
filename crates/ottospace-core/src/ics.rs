//! A small iCalendar (RFC 5545) reader: a feed's events, and when each happens in a span of time.
//! Pure: the shell reads the feed and passes in the offsets of the time zones it names.
//!
//! Read: VEVENT with DTSTART, DTEND or DURATION (UTC, floating, `TZID=`, `VALUE=DATE`), SUMMARY,
//! LOCATION, DESCRIPTION, URL, UID, STATUS, TRANSP, X-MICROSOFT-CDO-BUSYSTATUS, RRULE (DAILY, WEEKLY, MONTHLY, YEARLY with INTERVAL,
//! UNTIL, COUNT, BYDAY, BYMONTHDAY, BYMONTH, BYSETPOS, WKST), EXDATE, RDATE, RECURRENCE-ID;
//! VTIMEZONE with STANDARD and DAYLIGHT. An RDATE period (`VALUE=PERIOD`) counts by its start,
//! with the event's own length; an RDATE of a whole day for a timed event, or the other way, is
//! left out. A rule with another part (BYWEEKNO, BYYEARDAY, BYHOUR...) gives its first occurrence
//! only. VTODO and VJOURNAL are not read. Of ATTENDEE lines, only the user's own PARTSTAT, when
//! the caller names the user's address (`parse_for`): no other attendee is kept.

/// The most of a feed that is read: the rest is left out.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Events and time zones read from one feed.
const MAX_COMPONENTS: usize = 20_000;
/// Characters kept of a property's value.
const MAX_VALUE: usize = 4_000;
/// Dates of one EXDATE list, and of all of an event's; the same for RDATE.
const MAX_EXDATES: usize = 1_000;
const MAX_RDATES: usize = 1_000;
/// ATTENDEE lines of one event looked at for the user's own.
const MAX_ATTENDEES: usize = 1_000;
/// Occurrences one expansion returns.
pub const MAX_OCCURRENCES: usize = 500;
/// The longest event: a longer one is cut to this.
const MAX_DURATION: i64 = 14 * DAY;
/// Days a rule with COUNT is followed from its start, and all rules of a feed together.
const MAX_SCAN: i64 = 7_400;
pub const SCAN_BUDGET: i64 = 2_000_000;
/// STANDARD and DAYLIGHT parts read of one VTIMEZONE, and changes of offset in one zone's table.
const MAX_PARTS: usize = 16;
const MAX_CHANGES: usize = 1_000;
const DAY: i64 = 86_400;

/// A time as the feed writes it. Seconds since 1970; `Local` and `Date` count as if the local
/// clock were UTC.
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    Utc(i64),
    /// Floating (no zone) or in the named zone.
    Local {
        at: i64,
        zone: Option<String>,
    },
    /// A whole day: days since 1970.
    Date(i64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq)]
struct Rule {
    freq: Freq,
    interval: i64,
    until: Option<When>,
    count: Option<i64>,
    /// (ordinal, weekday): 0 is every such weekday; 1 the first, -1 the last. Monday is 0.
    by_day: Vec<(i64, i64)>,
    by_month_day: Vec<i64>,
    by_month: Vec<i64>,
    /// Positions kept among a period's selected days: 1 the first, -1 the last.
    by_set_pos: Vec<i64>,
    week_start: i64,
    /// A part this reader does not follow: only the first occurrence is given.
    unsupported: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub uid: String,
    start: Option<When>,
    end: Option<When>,
    duration: Option<i64>,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub url: String,
    cancelled: bool,
    /// `STATUS:TENTATIVE`.
    tentative: bool,
    /// `TRANSP:TRANSPARENT`: the time stays free.
    transparent: bool,
    /// `X-MICROSOFT-CDO-BUSYSTATUS`, which Outlook writes and which outranks the two above.
    busy_status: Option<Show>,
    rule: Option<Rule>,
    exdates: Vec<When>,
    rdates: Vec<When>,
    recurrence_id: Option<When>,
    /// The user's own ATTENDEE line: whether it says DECLINED. `None`: no line for the user.
    declined: Option<bool>,
    attendees: usize,
}

impl Event {
    /// Every time the event names: a zone any of them uses must be known.
    fn times(&self) -> impl Iterator<Item = &When> {
        [&self.start, &self.end, &self.recurrence_id].into_iter().flatten().chain(&self.exdates).chain(&self.rdates)
    }
}

/// One STANDARD or DAYLIGHT part of a VTIMEZONE.
#[derive(Clone, Debug, Default, PartialEq)]
struct ZonePart {
    start: Option<i64>,
    from: Option<i64>,
    to: Option<i64>,
    rule: Option<Rule>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Zone {
    id: String,
    parts: Vec<ZonePart>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub events: Vec<Event>,
    zones: Vec<Zone>,
}

/// A zone's offsets: from each UTC second on (sorted), seconds east of UTC. The first also
/// applies before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table(pub Vec<(i64, i64)>);

impl Table {
    pub fn fixed(offset: i64) -> Self {
        Self(vec![(i64::MIN, offset)])
    }

    /// The offset at a UTC second.
    pub fn at(&self, utc: i64) -> i64 {
        let after = self.0.partition_point(|(from, _)| *from <= utc);
        self.0.get(after.saturating_sub(1)).map_or(0, |(_, offset)| *offset)
    }

    /// The UTC second of a local one: the earlier of two in an hour that repeats; in an hour
    /// that is skipped, as the clock before the change would have it.
    pub fn to_utc(&self, local: i64) -> i64 {
        let mut fits = self.0.iter().map(|(_, o)| local.saturating_sub(*o)).filter(|utc| self.at(*utc) == local - utc);
        let first = fits.next();
        match first {
            Some(utc) => fits.fold(utc, i64::min),
            None => local.saturating_sub(self.at(local.saturating_sub(self.at(local)) - 3_600)),
        }
    }
}

/// The offsets the shell knows: the user's own zone (for floating times and whole days) and those
/// of named zones the feed does not define (`named_zones`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones {
    pub local: Table,
    pub named: Vec<(String, Table)>,
}

/// How an entry holds the user's time, as the feed marks it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Busy,
    Tentative,
    /// The time stays free: `TRANSP:TRANSPARENT`, or Outlook's FREE.
    Free,
    /// Out of office: Outlook's OOF.
    Away,
}

impl Show {
    pub fn name(self) -> &'static str {
        match self {
            Show::Busy => "busy",
            Show::Tentative => "tentative",
            Show::Free => "free",
            Show::Away => "away",
        }
    }
}

impl Event {
    /// Outlook's busy status, else `STATUS:TENTATIVE`, else `TRANSP:TRANSPARENT`, else busy.
    fn show(&self) -> Show {
        let fallback = match (self.tentative, self.transparent) {
            (true, _) => Show::Tentative,
            (false, true) => Show::Free,
            (false, false) => Show::Busy,
        };
        self.busy_status.unwrap_or(fallback)
    }
}

/// An event as it happens: UTC seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    pub uid: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub url: String,
    pub show: Show,
}

/// The text opens a calendar: a `BEGIN:VCALENDAR` line. Not so for a sign-in page served in its
/// place, which `parse` would read as an empty feed.
pub fn is_calendar(text: &str) -> bool {
    cut(text, MAX_BYTES)
        .lines()
        .any(|line| line.trim_matches(['\u{feff}', ' ', '\r']).eq_ignore_ascii_case("BEGIN:VCALENDAR"))
}

/// Reads a feed. Anything it cannot read is left out; it never fails.
pub fn parse(text: &str) -> Feed {
    parse_for(text, None)
}

/// As `parse`, and an event `me` (the user's address) declined is left out of `expand`.
pub fn parse_for(text: &str, me: Option<&str>) -> Feed {
    let text = cut(text, MAX_BYTES);
    let mut feed = Feed::default();
    let mut path: Vec<String> = Vec::new();
    let mut event: Option<Event> = None;
    let mut zone: Option<Zone> = None;
    let mut part: Option<ZonePart> = None;
    for line in unfold(text) {
        let Some((name, params, value)) = content(&line) else { continue };
        match name.as_str() {
            "BEGIN" => {
                let kind = value.trim().to_ascii_uppercase();
                let parent = path.last().map(String::as_str);
                let room = feed.events.len() + feed.zones.len() < MAX_COMPONENTS;
                match (kind.as_str(), parent) {
                    ("VEVENT", Some("VCALENDAR")) if room => event = Some(Event::default()),
                    ("VTIMEZONE", Some("VCALENDAR")) if room => zone = Some(Zone::default()),
                    ("STANDARD" | "DAYLIGHT", Some("VTIMEZONE")) if zone.is_some() => part = Some(ZonePart::default()),
                    _ => {}
                }
                // A file that only opens components must not grow this without end.
                if path.len() < 16 {
                    path.push(kind);
                }
            }
            "END" => {
                let kind = value.trim().to_ascii_uppercase();
                if path.last() != Some(&kind) {
                    continue;
                }
                path.pop();
                match kind.as_str() {
                    "VEVENT" => feed.events.extend(event.take().filter(|e| e.start.is_some())),
                    "VTIMEZONE" => feed.zones.extend(zone.take().filter(|z| !z.id.is_empty())),
                    "STANDARD" | "DAYLIGHT" => {
                        if let (Some(zone), Some(part)) = (zone.as_mut(), part.take())
                            && zone.parts.len() < MAX_PARTS
                        {
                            zone.parts.push(part);
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                let here = path.last().map(String::as_str);
                match here {
                    Some("VEVENT") => {
                        if let Some(event) = event.as_mut() {
                            event_property(event, &name, &params, value, me);
                        }
                    }
                    Some("VTIMEZONE") if name == "TZID" => {
                        if let Some(zone) = zone.as_mut() {
                            zone.id = cut(value.trim(), 200).to_string();
                        }
                    }
                    Some("STANDARD" | "DAYLIGHT") => {
                        if let Some(part) = part.as_mut() {
                            zone_property(part, &name, value);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    feed
}

/// The named zones the feed's events use and do not define: the shell looks them up.
pub fn named_zones(feed: &Feed) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let defined = |name: &str| feed.zones.iter().any(|z| z.id == name);
    for when in feed.events.iter().flat_map(Event::times) {
        if let When::Local { zone: Some(name), .. } = when
            && !defined(name)
            && !names.contains(name)
            && names.len() < 64
        {
            names.push(name.clone());
        }
    }
    names
}

/// The occurrences that overlap `from..to` (UTC seconds), by start, at most `MAX_OCCURRENCES`.
pub fn expand(feed: &Feed, from: i64, to: i64, zones: &Zones) -> Vec<Occurrence> {
    expand_counted(feed, from, to, zones).0
}

/// As `expand`, and the work it took: days looked at, for zones and rules together. Never more
/// than `SCAN_BUDGET` and a little: a feed is other people's text.
pub fn expand_counted(feed: &Feed, from: i64, to: i64, zones: &Zones) -> (Vec<Occurrence>, i64) {
    expand_within(feed, (from, to), zones, SCAN_BUDGET)
}

/// As `expand_counted`, with at most `budget` of work: what is left of one after an expansion
/// before it, so two together cost no more than one.
pub fn expand_within(feed: &Feed, (from, to): (i64, i64), zones: &Zones, budget: i64) -> (Vec<Occurrence>, i64) {
    let (start, mut budget) = (budget, budget);
    let years = year_of(from.saturating_sub(DAY))..=year_of(to.saturating_add(DAY));
    // Only the zones an event names: a feed may define hundreds it never uses.
    let named: Vec<&str> = feed
        .events
        .iter()
        .flat_map(Event::times)
        .filter_map(|when| match when {
            When::Local { zone: Some(name), .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let mut tables: Vec<(&str, Table)> = Vec::new();
    for zone in feed.zones.iter().filter(|z| named.contains(&z.id.as_str())) {
        if !tables.iter().any(|(id, _)| *id == zone.id) {
            tables.push((zone.id.as_str(), zone.table(years.clone(), &mut budget)));
        }
    }
    let table = |zone: Option<&str>| -> &Table {
        let Some(name) = zone else { return &zones.local };
        let defined = tables.iter().find(|(id, _)| *id == name).map(|(_, t)| t);
        defined.or_else(|| zones.named.iter().find(|(id, _)| id == name).map(|(_, t)| t)).unwrap_or(&zones.local)
    };
    let utc = |when: &When| -> i64 {
        match when {
            When::Utc(at) => *at,
            When::Local { at, zone } => table(zone.as_deref()).to_utc(*at),
            When::Date(day) => zones.local.to_utc(day.saturating_mul(DAY)),
        }
    };
    // Occurrences moved or changed by an event of their own: (uid, original start).
    let mut overrides: Vec<(&str, i64)> =
        feed.events.iter().filter_map(|e| Some((e.uid.as_str(), utc(e.recurrence_id.as_ref()?)))).collect();
    overrides.sort_unstable();
    // Series the user declined: an override with no line of the user's is declined with them.
    let declined: Vec<&str> = feed
        .events
        .iter()
        .filter(|e| e.recurrence_id.is_none() && e.declined == Some(true))
        .map(|e| e.uid.as_str())
        .collect();
    let mut out = Vec::new();
    'events: for event in &feed.events {
        // RDATEs give up to a thousand occurrences an event, each with its text: keep few.
        if out.len() >= 2 * MAX_OCCURRENCES {
            earliest(&mut out);
        }
        let Some(start) = event.start.as_ref() else { continue };
        // An override declined or cancelled hides its occurrence only; a series, all but overrides.
        let inherited =
            event.declined.is_none() && event.recurrence_id.is_some() && declined.contains(&event.uid.as_str());
        if event.cancelled || event.declined == Some(true) || inherited {
            continue;
        }
        let all_day = matches!(start, When::Date(_));
        let first_utc = utc(start);
        let duration = match (&event.end, event.duration) {
            (Some(When::Date(end)), _) if all_day => match start {
                When::Date(day) => (end - day).saturating_mul(DAY),
                _ => DAY,
            },
            (Some(end), _) => utc(end).saturating_sub(first_utc),
            (None, Some(duration)) => duration,
            (None, None) if all_day => DAY,
            (None, None) => 0,
        }
        .clamp(0, MAX_DURATION);
        let mut push = |begin: i64, end: i64| {
            if begin < to && (end > from || (end == begin && begin >= from)) {
                out.push(Occurrence {
                    uid: event.uid.clone(),
                    start: begin,
                    end,
                    all_day,
                    summary: event.summary.clone(),
                    location: event.location.clone(),
                    description: event.description.clone(),
                    url: event.url.clone(),
                    show: event.show(),
                });
            }
        };
        let rule = event.rule.as_ref().filter(|r| !r.unsupported && event.recurrence_id.is_none());
        // An override is one occurrence: its RDATEs mean nothing.
        let rdates = if event.recurrence_id.is_none() { event.rdates.as_slice() } else { &[] };
        if rule.is_none() && rdates.is_empty() {
            let end = if all_day { day_end(start, duration, &zones.local) } else { first_utc + duration };
            push(first_utc, end);
            continue;
        }
        // The rule counts days in the zone of its start: UTC for a `Z` time.
        let (zone_table, local_first) = match start {
            When::Utc(at) => (Table::fixed(0), *at),
            When::Local { at, zone } => (table(zone.as_deref()).clone(), *at),
            When::Date(day) => (zones.local.clone(), day.saturating_mul(DAY)),
        };
        let first_day = local_first.div_euclid(DAY);
        let time_of_day = local_first.rem_euclid(DAY);
        let mut set = SetDays::default();
        let last_day = match rule.map(|r| (r, r.count)) {
            None => first_day, // no rule: DTSTART, and the RDATEs below
            Some((rule, Some(count))) => {
                let mut seen = 0;
                let mut day = first_day;
                let stop = (to.div_euclid(DAY) + 2).min(first_day + MAX_SCAN);
                while day <= stop && seen < count && budget > 0 {
                    seen += i64::from(occurs(rule, first_day, day, &mut set));
                    day += 1;
                    budget -= 1 + std::mem::take(&mut set.work);
                }
                if seen < count && day <= stop {
                    continue; // out of budget: left out rather than wrong
                }
                day - 1
            }
            Some((_, None)) => i64::MAX,
        };
        let until = rule.and_then(|r| r.until.as_ref()).map(|until| match until {
            When::Date(day) => zone_table.to_utc((day + 1).saturating_mul(DAY)) - 1,
            When::Local { at, zone: None } => zone_table.to_utc(*at),
            other => utc(other),
        });
        // Exceptions converted once, then looked up: an event may list a thousand.
        let span_days = duration / DAY + 1;
        let low = (from.saturating_sub(DAY)).div_euclid(DAY) - span_days;
        let high = to.saturating_add(DAY).div_euclid(DAY);
        budget -= (event.exdates.len() + rdates.len()) as i64 + (high - low).max(0);
        if budget <= 0 {
            continue;
        }
        let (mut ex_days, mut ex_times): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
        for ex in &event.exdates {
            match ex {
                When::Date(day) => ex_days.push(*day),
                other => ex_times.push(utc(other)),
            }
        }
        ex_days.sort_unstable();
        ex_times.sort_unstable();
        let excluded =
            |begin: i64, day: i64| ex_days.binary_search(&day).is_ok() || ex_times.binary_search(&begin).is_ok();
        // (start, local day) of the rule's occurrences and the RDATEs, each start once.
        let mut starts: Vec<(i64, i64)> = Vec::new();
        for day in low.max(first_day)..=high.min(last_day) {
            let on = rule.map_or(day == first_day, |rule| occurs(rule, first_day, day, &mut set));
            budget -= std::mem::take(&mut set.work);
            if budget <= 0 {
                continue 'events; // out of budget: left out rather than wrong
            }
            let begin = zone_table.to_utc(day * DAY + time_of_day);
            if on && !until.is_some_and(|until| begin > until) {
                starts.push((begin, day));
            }
        }
        for rdate in rdates.iter().filter(|r| matches!(r, When::Date(_)) == all_day) {
            let begin = utc(rdate);
            let day = match rdate {
                When::Date(day) => *day,
                _ => (begin + zone_table.at(begin)).div_euclid(DAY),
            };
            starts.push((begin, day));
        }
        starts.sort_unstable();
        starts.dedup_by_key(|(begin, _)| *begin);
        for (begin, day) in starts {
            if excluded(begin, day) || overrides.binary_search(&(event.uid.as_str(), begin)).is_ok() {
                continue;
            }
            let end = if all_day { day_end(&When::Date(day), duration, &zones.local) } else { begin + duration };
            push(begin, end);
        }
    }
    earliest(&mut out);
    (out, start - budget)
}

/// The first `MAX_OCCURRENCES`, by start.
fn earliest(out: &mut Vec<Occurrence>) {
    out.sort_by(|a, b| (a.start, a.end, &a.summary).cmp(&(b.start, b.end, &b.summary)));
    out.truncate(MAX_OCCURRENCES);
}

/// The end of a whole-day event that starts at `start` and lasts `duration`: a local midnight.
fn day_end(start: &When, duration: i64, local: &Table) -> i64 {
    let When::Date(day) = start else { return 0 };
    local.to_utc(day.saturating_mul(DAY) + duration.max(DAY))
}

/// `N` local midnights from `back` days before the day `now` is in: UTC seconds.
pub fn days<const N: usize>(now: i64, local: &Table, back: i64) -> [i64; N] {
    let day = local_day(now, local) - back;
    std::array::from_fn(|n| local.to_utc((day + n as i64) * DAY))
}

/// The local day `now` (UTC seconds) is in, as days since 1970.
pub fn local_day(now: i64, local: &Table) -> i64 {
    now.saturating_add(local.at(now)).div_euclid(DAY)
}

impl Zone {
    /// The zone's offsets over these years. Each day looked at is charged to `budget`.
    fn table(&self, years: std::ops::RangeInclusive<i64>, budget: &mut i64) -> Table {
        let mut changes: Vec<(i64, i64, i64)> = Vec::new(); // (utc, from, to)
        for part in &self.parts {
            if *budget <= 0 || changes.len() >= MAX_CHANGES {
                break;
            }
            let (Some(start), Some(from), Some(to)) = (part.start, part.from, part.to) else { continue };
            match part.rule.as_ref().filter(|r| !r.unsupported) {
                None => changes.push((start - from, from, to)),
                Some(rule) => {
                    let (first_day, time) = (start.div_euclid(DAY), start.rem_euclid(DAY));
                    let mut set = SetDays::default();
                    for year in years.clone() {
                        let months =
                            if rule.by_month.is_empty() { vec![civil(first_day).1] } else { rule.by_month.clone() };
                        for month in months {
                            for d in 1..=month_len(year, month) {
                                *budget -= 1;
                                let day = days_from_civil(year, month, d);
                                let local = day * DAY + time;
                                let until = rule.until.as_ref().map(|u| match u {
                                    When::Utc(at) => *at,
                                    When::Local { at, .. } => at - from,
                                    When::Date(day) => day * DAY,
                                });
                                if occurs(rule, first_day, day, &mut set) && until.is_none_or(|u| local - from <= u) {
                                    changes.push((local - from, from, to));
                                }
                                *budget -= std::mem::take(&mut set.work);
                            }
                        }
                    }
                }
            }
        }
        changes.sort_unstable();
        changes.truncate(MAX_CHANGES);
        let Some(&(_, first, _)) = changes.first() else { return Table::fixed(0) };
        let mut table = vec![(i64::MIN, first)];
        table.extend(changes.iter().map(|(at, _, to)| (*at, *to)));
        Table(table)
    }
}

/// The days a BYSETPOS rule selects in its last period looked at, so each period is worked out
/// once. `work` counts the days looked at, for the caller's budget.
#[derive(Default)]
struct SetDays {
    from: Option<i64>,
    days: Vec<i64>,
    work: i64,
}

/// Whether a rule that started on `first` has an occurrence on `day` (days since 1970). COUNT
/// and UNTIL are the caller's.
fn occurs(rule: &Rule, first: i64, day: i64, set: &mut SetDays) -> bool {
    if day < first || !selected(rule, first, day) {
        return false;
    }
    if rule.by_set_pos.is_empty() {
        return true;
    }
    // The period's days before `first` count too: positions are of the whole period.
    let (lo, hi) = period(rule, day);
    if set.from != Some(lo) {
        set.from = Some(lo);
        set.days = (lo..=hi).filter(|d| selected(rule, first, *d)).collect();
        set.work += hi - lo + 1;
    }
    let Ok(at) = set.days.binary_search(&day) else { return false };
    let (at, len) = (at as i64, set.days.len() as i64);
    rule.by_set_pos.iter().any(|&p| p == at + 1 || p == at - len)
}

/// The first and last day of the period of `day` that BYSETPOS counts in: the FREQ's.
fn period(rule: &Rule, day: i64) -> (i64, i64) {
    let (y, m, _) = civil(day);
    match rule.freq {
        Freq::Daily => (day, day),
        Freq::Weekly => (week_of(rule, day), week_of(rule, day) + 6),
        Freq::Monthly => (days_from_civil(y, m, 1), days_from_civil(y, m, month_len(y, m))),
        Freq::Yearly => (days_from_civil(y, 1, 1), days_from_civil(y, 12, 31)),
    }
}

/// The first day of the week of `day`, by WKST.
fn week_of(rule: &Rule, day: i64) -> i64 {
    day - (weekday(day) + 7 - rule.week_start) % 7
}

/// As `occurs`, before BYSETPOS and without the start: whether the other parts name `day`.
fn selected(rule: &Rule, first: i64, day: i64) -> bool {
    let ((fy, fm, fd), (y, m, d)) = (civil(first), civil(day));
    let wd = weekday(day);
    if !rule.by_month.is_empty() && !rule.by_month.contains(&m) {
        return false;
    }
    let on_weekday = || rule.by_day.iter().any(|(_, w)| *w == wd);
    match rule.freq {
        Freq::Daily => {
            (day - first) % rule.interval == 0
                && (rule.by_day.is_empty() || on_weekday())
                && (rule.by_month_day.is_empty() || month_day(&rule.by_month_day, y, m, d))
        }
        Freq::Weekly => {
            let weeks = (week_of(rule, day) - week_of(rule, first)) / 7;
            weeks % rule.interval == 0 && if rule.by_day.is_empty() { wd == weekday(first) } else { on_weekday() }
        }
        Freq::Monthly => ((y - fy) * 12 + m - fm) % rule.interval == 0 && in_month(rule, y, m, d, wd, fd),
        Freq::Yearly => {
            let month = !rule.by_month.is_empty() || m == fm;
            (y - fy) % rule.interval == 0 && month && in_month(rule, y, m, d, wd, fd)
        }
    }
}

/// Whether day `d` of the month is one the rule's BYMONTHDAY or BYDAY names, or `default`.
fn in_month(rule: &Rule, y: i64, m: i64, d: i64, weekday: i64, default: i64) -> bool {
    let len = month_len(y, m);
    let by_day = || {
        rule.by_day.iter().any(|&(n, w)| {
            w == weekday && (n == 0 || (n > 0 && (d - 1) / 7 + 1 == n) || (n < 0 && (len - d) / 7 + 1 == -n))
        })
    };
    // Both lists: a day both name (`BYMONTHDAY=1,8,15;BYDAY=1MO` is the first Monday, if one of them).
    match (rule.by_month_day.is_empty(), rule.by_day.is_empty()) {
        (false, true) => month_day(&rule.by_month_day, y, m, d),
        (false, false) => month_day(&rule.by_month_day, y, m, d) && by_day(),
        (true, false) => by_day(),
        (true, true) => d == default,
    }
}

fn month_day(days: &[i64], y: i64, m: i64, d: i64) -> bool {
    let len = month_len(y, m);
    days.iter().any(|&n| (n > 0 && n == d) || (n < 0 && len + 1 + n == d))
}

/// Monday is 0. 1970-01-01 was a Thursday.
pub(crate) fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// Days since 1970 of a date (proleptic Gregorian), and back (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn year_of(seconds: i64) -> i64 {
    civil(seconds.div_euclid(DAY)).0
}

fn month_len(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn event_property(event: &mut Event, name: &str, params: &[(String, String)], value: &str, me: Option<&str>) {
    let zone = || param(params, "TZID").map(|z| cut(z.trim_start_matches('/'), 200).to_string());
    let date = param(params, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    match name {
        "UID" => event.uid = cut(value, 400).to_string(),
        "SUMMARY" => event.summary = unescape(value),
        "LOCATION" => event.location = unescape(value),
        "DESCRIPTION" => event.description = unescape(value),
        "URL" => event.url = cut(value.trim(), 2_000).to_string(),
        "STATUS" => {
            event.cancelled = value.trim().eq_ignore_ascii_case("CANCELLED");
            event.tentative = value.trim().eq_ignore_ascii_case("TENTATIVE");
        }
        "TRANSP" => event.transparent = value.trim().eq_ignore_ascii_case("TRANSPARENT"),
        // WORKINGELSEWHERE holds the time as BUSY does; an unknown value says nothing.
        "X-MICROSOFT-CDO-BUSYSTATUS" => {
            event.busy_status = match value.trim().to_ascii_uppercase().as_str() {
                "FREE" => Some(Show::Free),
                "TENTATIVE" => Some(Show::Tentative),
                "BUSY" | "WORKINGELSEWHERE" => Some(Show::Busy),
                "OOF" => Some(Show::Away),
                _ => None,
            }
        }
        "DTSTART" => event.start = when(value, zone(), date),
        "DTEND" => event.end = when(value, zone(), date),
        "DURATION" => event.duration = duration(value),
        "RRULE" => event.rule = rule(value),
        "RECURRENCE-ID" => event.recurrence_id = when(value, zone(), date),
        "ATTENDEE" if event.attendees < MAX_ATTENDEES => {
            event.attendees += 1;
            let address = |a: &str| {
                let a = a.trim();
                let bare = a.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).map_or(a, |_| &a[7..]);
                me.is_some_and(|me| !me.is_empty() && bare.eq_ignore_ascii_case(me.trim()))
            };
            // The first line that is the user's counts.
            if event.declined.is_none() && (address(value) || param(params, "EMAIL").is_some_and(address)) {
                event.declined = Some(param(params, "PARTSTAT").is_some_and(|p| p.eq_ignore_ascii_case("DECLINED")));
            }
        }
        "EXDATE" => dates(&mut event.exdates, MAX_EXDATES, value, zone, date),
        "RDATE" => dates(&mut event.rdates, MAX_RDATES, value, zone, date),
        _ => {}
    }
}

/// A comma list of times added to `list`, which holds at most `max`. A period
/// (`20261113T090000Z/PT1H`) by its start.
fn dates(list: &mut Vec<When>, max: usize, value: &str, zone: impl Fn() -> Option<String>, date: bool) {
    for one in value.split(',').take(max) {
        let one = one.split_once('/').map_or(one, |(start, _)| start);
        if list.len() < max
            && let Some(at) = when(one, zone(), date)
        {
            list.push(at);
        }
    }
}

fn zone_property(part: &mut ZonePart, name: &str, value: &str) {
    match name {
        "DTSTART" => {
            part.start = match when(value, None, false) {
                Some(When::Local { at, .. } | When::Utc(at)) => Some(at),
                _ => None,
            }
        }
        "TZOFFSETFROM" => part.from = offset(value),
        "TZOFFSETTO" => part.to = offset(value),
        "RRULE" => part.rule = rule(value),
        _ => {}
    }
}

/// `+0100`, `-0530`, `+013045`: seconds east of UTC.
fn offset(value: &str) -> Option<i64> {
    let value = value.trim();
    let (sign, digits) = match value.as_bytes().first()? {
        b'+' => (1, &value[1..]),
        b'-' => (-1, &value[1..]),
        _ => return None,
    };
    if !(digits.len() == 4 || digits.len() == 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |range: std::ops::Range<usize>| digits.get(range).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let (h, m, s) = (n(0..2), n(2..4), n(4..6));
    (h < 24 && m < 60 && s < 60).then_some(sign * (h * 3600 + m * 60 + s))
}

/// `20261113`, `20261113T090000`, `20261113T090000Z`.
fn when(value: &str, zone: Option<String>, date: bool) -> Option<When> {
    let value = value.trim();
    let b = value.as_bytes();
    let digits = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = value.get(range)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let (y, m, d) = (digits(0..4)?, digits(4..6)?, digits(6..8)?);
    if !(1..=12).contains(&m) || !(1..=month_len(y, m)).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    if date || b.len() == 8 {
        return (b.len() == 8).then_some(When::Date(day));
    }
    if b.get(8) != Some(&b'T') {
        return None;
    }
    let (h, min, s) = (digits(9..11)?, digits(11..13)?, digits(13..15)?);
    if h > 23 || min > 59 || s > 60 {
        return None;
    }
    let at = day * DAY + h * 3600 + min * 60 + s.min(59);
    match &value[15..] {
        "Z" | "z" => Some(When::Utc(at)),
        "" => Some(When::Local { at, zone }),
        _ => None,
    }
}

/// `PT1H30M`, `P1D`, `P2W`: seconds.
fn duration(value: &str) -> Option<i64> {
    let value = value.trim();
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let rest = rest.strip_prefix('P')?;
    let (mut total, mut number, mut time) = (0i64, None::<i64>, false);
    for c in rest.chars() {
        match c {
            '0'..='9' => number = Some(number.unwrap_or(0).checked_mul(10)?.checked_add(i64::from(c as u8 - b'0'))?),
            'T' => time = true,
            unit => {
                let n = number.take()?;
                let scale = match (unit, time) {
                    ('W', false) => 7 * DAY,
                    ('D', false) => DAY,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                total = total.checked_add(n.checked_mul(scale)?)?;
            }
        }
    }
    (number.is_none()).then_some(sign * total.min(MAX_DURATION))
}

fn rule(value: &str) -> Option<Rule> {
    let mut rule = Rule {
        freq: Freq::Daily,
        interval: 1,
        until: None,
        count: None,
        by_day: Vec::new(),
        by_month_day: Vec::new(),
        by_month: Vec::new(),
        by_set_pos: Vec::new(),
        week_start: 0,
        unsupported: false,
    };
    let mut freq = None;
    for part in value.trim().split(';').take(32) {
        let (key, value) = part.split_once('=')?;
        let list = || value.split(',').take(64);
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match value.to_ascii_uppercase().as_str() {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => {
                        rule.unsupported = true;
                        Freq::Daily
                    }
                })
            }
            "INTERVAL" => rule.interval = value.parse::<i64>().ok()?.clamp(1, 1_000),
            "COUNT" => rule.count = Some(value.parse::<i64>().ok()?.clamp(0, 100_000)),
            "UNTIL" => rule.until = Some(when(value, None, false)?),
            "BYDAY" => rule.by_day = list().map(day_of).collect::<Option<_>>()?,
            "BYMONTHDAY" => {
                rule.by_month_day = list()
                    .map(|n| n.parse::<i64>().ok().filter(|n| (-31..=31).contains(n) && *n != 0))
                    .collect::<Option<_>>()?
            }
            "BYMONTH" => {
                rule.by_month =
                    list().map(|n| n.parse::<i64>().ok().filter(|n| (1..=12).contains(n))).collect::<Option<_>>()?
            }
            "BYSETPOS" => {
                rule.by_set_pos = list()
                    .map(|n| n.parse::<i64>().ok().filter(|n| (-366..=366).contains(n) && *n != 0))
                    .collect::<Option<_>>()?
            }
            "WKST" => rule.week_start = day_of(value).filter(|(n, _)| *n == 0)?.1,
            _ => rule.unsupported = true,
        }
    }
    rule.freq = freq?;
    // Each list once: `BYMONTH=1,1,1,…` must not multiply the work.
    rule.by_day.sort_unstable();
    rule.by_day.dedup();
    rule.by_month_day.sort_unstable();
    rule.by_month_day.dedup();
    rule.by_month.sort_unstable();
    rule.by_month.dedup();
    rule.by_set_pos.sort_unstable();
    rule.by_set_pos.dedup();
    // An ordinal BYDAY of a year with no month counts weeks of the year: not followed.
    let ordinal = rule.by_day.iter().any(|(n, _)| *n != 0);
    // So do positions among a year's days: without BYMONTH this reads only DTSTART's month.
    let year_set = !rule.by_set_pos.is_empty() && !(rule.by_day.is_empty() && rule.by_month_day.is_empty());
    if (rule.freq == Freq::Yearly && (ordinal || year_set) && rule.by_month.is_empty())
        || (ordinal && matches!(rule.freq, Freq::Daily | Freq::Weekly))
    {
        rule.unsupported = true;
    }
    Some(rule)
}

/// `MO`, `2TU`, `-1FR`.
fn day_of(text: &str) -> Option<(i64, i64)> {
    let text = text.trim();
    let split = text.len().checked_sub(2)?;
    let (n, name) = (text.get(..split)?, text.get(split..)?);
    let n = if n.is_empty() { 0 } else { n.parse::<i64>().ok().filter(|n| (-53..=53).contains(n) && *n != 0)? };
    let day = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| d.eq_ignore_ascii_case(name))?;
    Some((n, day as i64))
}

/// Lines with their continuations joined (a line that starts with a space or a tab goes on the
/// one before). Each at most `MAX_VALUE` * 4 bytes.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match (raw.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => {
                if last.len() + rest.len() <= MAX_VALUE * 4 {
                    last.push_str(rest);
                }
            }
            _ => lines.push(cut(raw, MAX_VALUE * 4).to_string()),
        }
    }
    lines
}

/// `NAME;PARAM=a;PARAM="b:c":value`: the name in capitals, the parameters and the value.
/// A content line: its name, its parameters and its value.
type Line<'a> = (String, Vec<(String, String)>, &'a str);

fn content(line: &str) -> Option<Line<'_>> {
    let mut quoted = false;
    let colon = line.char_indices().find(|(_, c)| {
        if *c == '"' {
            quoted = !quoted;
        }
        *c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon.0], &line[colon.0 + 1..]);
    // Split at `;` outside quotes: `CN="a;PARTSTAT=DECLINED"` is one parameter.
    let mut quoted = false;
    let mut parts = head.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    let name = parts.next()?.trim().to_ascii_uppercase();
    if name.is_empty() || name.len() > 64 {
        return None;
    }
    let params = parts
        .take(32)
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some((name, params, value))
}

fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// TEXT's escapes undone: `\,` `\;` `\\` `\n`. At most `MAX_VALUE` characters.
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars().take(MAX_VALUE);
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            (c, false) => out.push(c),
        }
    }
    out
}

/// At most `max` bytes of `text`, cut at a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests;
