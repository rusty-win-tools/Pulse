use chrono::{Datelike, Months, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Component, Path, Prefix},
};

const MAX_VALUE: u64 = 999_999_999_999;
const MAX_PLANS: usize = 32;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    Requests,
    Tokens,
    Credits,
    Usd,
}

impl Unit {
    pub const ALL: [Self; 4] = [Self::Requests, Self::Tokens, Self::Credits, Self::Usd];

    pub fn name(self) -> &'static str {
        match self {
            Self::Requests => "Requests",
            Self::Tokens => "Tokens",
            Self::Credits => "Credits",
            Self::Usd => "USD",
        }
    }

    // Store dollars as integer cents. Do not round imported fractions or mix units.
    pub fn parse(self, text: &str) -> Result<u64, String> {
        let text = text.trim();
        let bad = || {
            if self == Self::Usd {
                "Use a non-negative USD amount with at most two decimal places.".to_owned()
            } else {
                "Use a non-negative whole number without separators.".to_owned()
            }
        };
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) if self == Self::Usd && (1..=2).contains(&fraction.len()) => {
                (whole, fraction)
            }
            Some(_) => return Err(bad()),
            None => (text, ""),
        };
        if whole.is_empty()
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|c| c.is_ascii_digit())
        {
            return Err(bad());
        }
        let raw = if self == Self::Usd {
            format!("{whole}{fraction:0<2}")
        } else {
            whole.to_owned()
        };
        raw.parse()
            .ok()
            .filter(|&v| v <= MAX_VALUE)
            .ok_or_else(|| format!("Maximum per amount: {}.", self.format(MAX_VALUE)))
    }

    pub fn input(self, value: u64) -> String {
        if self == Self::Usd {
            format!("{}.{:02}", value / 100, value % 100)
        } else {
            value.to_string()
        }
    }

    pub fn format(self, value: u64) -> String {
        let mut text = self.input(value);
        let mut offset = text.find('.').unwrap_or(text.len());
        while offset > 3 {
            offset -= 3;
            text.insert(offset, ',');
        }
        if self == Self::Usd {
            text.insert(0, '$');
        }
        text
    }
}

type Days = BTreeMap<NaiveDate, u64>;
pub type Changes = BTreeMap<usize, Days>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub name: String,
    pub unit: Unit,
    pub allowance: u64,
    pub fee: u64,
    pub day: u32,
    pub days: Days,
    pub updated: Option<i64>,
}

pub struct Cycle {
    pub start: NaiveDate,
    pub reset: NaiveDate,
    pub latest: Option<NaiveDate>,
    pub spent: Option<u64>,
}

impl Plan {
    pub fn new(name: &str, unit: Unit, limit: &str, fee: &str, day: &str) -> Result<Self, String> {
        let plan = Self {
            name: name.trim().into(),
            unit,
            allowance: unit.parse(limit).map_err(|e| format!("Allowance: {e}"))?,
            fee: Unit::Usd
                .parse(fee)
                .map_err(|e| format!("Monthly fee: {e}"))?,
            day: day.trim().parse().unwrap_or(0),
            days: Days::new(),
            updated: None,
        };
        plan.validate()?;
        Ok(plan)
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 48
            || self.name.contains(char::is_control)
        {
            return Err("Enter a subscription name of 1–48 characters.".into());
        }
        if !(1..=31).contains(&self.day) {
            return Err("Enter a monthly reset day from 1 to 31.".into());
        }
        if !(1..=MAX_VALUE).contains(&self.allowance) {
            return Err("Allowance must be greater than zero and within the amount limit.".into());
        }
        if self.fee > MAX_VALUE || self.days.values().any(|&v| v > MAX_VALUE) {
            return Err("Fee or daily usage exceeds the amount limit.".into());
        }
        Ok(())
    }

    pub fn cycle(&self, today: NaiveDate) -> Cycle {
        let month = Months::new(1);
        let first = today.with_day(1).unwrap();
        // Recompute from the configured day each month: Feb 28 must not turn Mar 31 into Mar 28.
        let reset_on = |first: NaiveDate| {
            first
                .with_day(self.day)
                .unwrap_or_else(|| (first + month).pred_opt().unwrap())
        };
        let this_reset = reset_on(first);
        let (start, reset) = if today >= this_reset {
            (this_reset, reset_on(first + month))
        } else {
            (reset_on(first - month), this_reset)
        };
        let latest = self.days.range(..=today).next_back().map(|(&day, _)| day);
        let spent = latest
            .filter(|day| *day >= start)
            .map(|_| self.days.range(start..=today).map(|(_, v)| v).sum());
        Cycle {
            start,
            reset,
            latest,
            spent,
        }
    }

    pub fn entry(
        &mut self,
        day: NaiveDate,
        value: &str,
        today: NaiveDate,
        now: i64,
    ) -> Result<(), String> {
        if day > today {
            return Err("Enter today or a past date.".into());
        }
        let amount = self.unit.parse(value)?;
        self.days.insert(day, amount);
        self.updated = Some(now);
        Ok(())
    }
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub plans: Vec<Plan>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Totals {
    pub plans: usize,
    pub reported: usize,
    pub spent: u64,
    pub remaining: u64,
    pub allowance: u64,
}

impl Ledger {
    pub fn configure(&mut self, index: Option<usize>, mut plan: Plan) -> Result<(), String> {
        let name = plan.name.to_lowercase();
        if self
            .plans
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != index && p.name.to_lowercase() == name)
        {
            return Err("Give each subscription a different name.".into());
        }
        if let Some(index) = index {
            let old = &mut self.plans[index];
            if old.unit != plan.unit && !old.days.is_empty() {
                return Err("Clear this subscription’s usage before changing units.".into());
            }
            plan.days = std::mem::take(&mut old.days);
            plan.updated = old.updated;
            *old = plan;
        } else {
            if self.plans.len() >= MAX_PLANS {
                return Err("Pulse supports up to 32 local subscriptions.".into());
            }
            self.plans.push(plan);
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), String> {
        if self.plans.len() > MAX_PLANS {
            return Err("Pulse supports up to 32 local subscriptions.".into());
        }
        let mut names = HashSet::new();
        for plan in &self.plans {
            plan.validate()?;
            if !names.insert(plan.name.to_lowercase()) {
                return Err("Give each subscription a different name.".into());
            }
        }
        Ok(())
    }

    pub fn totals(&self, unit: Unit, today: NaiveDate) -> Totals {
        let mut totals = Totals::default();
        for plan in self.plans.iter().filter(|p| p.unit == unit) {
            totals.plans += 1;
            if let Some(spent) = plan.cycle(today).spent {
                totals.reported += 1;
                totals.allowance += plan.allowance;
                totals.spent += spent;
                totals.remaining += plan.allowance.saturating_sub(spent);
            }
        }
        totals
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = match read(path, MIB * 2) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let ledger: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        ledger.validate()?;
        Ok(ledger)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > 2 * MIB as usize {
            return Err(
                "Local usage storage is full (2 MiB). Clear old usage before adding more.".into(),
            );
        }
        let pending = path.with_extension(format!("{}.pending", std::process::id()));
        let mut file = File::create_new(&pending).map_err(|e| e.to_string())?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = result.and_then(|_| fs::rename(&pending, path)) {
            let _ = fs::remove_file(pending);
            return Err(e.to_string());
        }
        Ok(())
    }

    pub fn preview(&self, path: &Path, today: NaiveDate) -> Result<Changes, String> {
        require_local_json(path)?;
        let bytes = read(path, MIB).map_err(|e| format!("Could not read JSON: {e}"))?;
        self.parse(&bytes, today)
    }

    fn parse(&self, bytes: &[u8], today: NaiveDate) -> Result<Changes, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Row<'a> {
            subscription: String,
            date: NaiveDate,
            // Preserve the exact decimal spelling, including fractions smaller than one cent.
            #[serde(borrow)]
            used: &'a serde_json::value::RawValue,
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let rows: Vec<Row<'_>> = serde_json::from_slice(bytes).map_err(|e| {
            format!("Invalid usage JSON near line {}, column {}. Each item needs subscription, date (YYYY-MM-DD) and used.", e.line(), e.column())
        })?;
        if rows.is_empty() || rows.len() > 10_000 {
            return Err("Choose a JSON array with 1–10,000 daily totals.".into());
        }
        let names: BTreeMap<_, _> = self
            .plans
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.to_lowercase(), i))
            .collect();
        let mut changes = Changes::new();
        for (i, row) in rows.into_iter().enumerate() {
            let number = i + 1;
            let Some(&id) = names.get(&row.subscription.trim().to_lowercase()) else {
                return Err(format!(
                    "Item {number}: unknown subscription. Add the named subscription first."
                ));
            };
            if row.date > today {
                return Err(format!("Item {number}: usage date is in the future."));
            }
            let raw = row.used.get();
            let text = if raw.starts_with('"') {
                serde_json::from_str(raw).map_err(|_| format!("Item {number}: invalid amount."))?
            } else {
                raw.to_owned()
            };
            let value = self.plans[id]
                .unit
                .parse(&text)
                .map_err(|e| format!("Item {number}: {e}"))?;
            if changes
                .entry(id)
                .or_default()
                .insert(row.date, value)
                .is_some()
            {
                return Err(format!(
                    "Item {number}: provide one total per subscription and day."
                ));
            }
        }
        Ok(changes)
    }

    pub fn apply(&mut self, changes: &Changes, now: i64) {
        for (&index, days) in changes {
            self.plans[index].days.extend(days);
            self.plans[index].updated = Some(now);
        }
    }
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(format!(
            "File exceeds {} MiB.",
            limit / MIB
        )));
    }
    Ok(bytes)
}

fn require_local_json(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
    };
    let hint =
        "Copy the .json file to a local folder outside network drives, links and sync folders.";
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(hint.into());
    };
    let Prefix::Disk(drive) = prefix.kind() else {
        return Err(hint.into());
    };
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // Local removable, fixed and RAM drives only; drive letters can also map to shares.
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        || !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
    {
        return Err(hint.into());
    }
    // Check from the drive down so a parent link cannot redirect a local import to a share.
    let mut current = std::path::PathBuf::from(format!("{}:\\", drive as char));
    let mut parts = path.components().skip(2).peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(name) = component else {
            return Err(hint.into());
        };
        if name.as_encoded_bytes().contains(&b':') {
            return Err(hint.into());
        }
        current.push(name);
        let info = fs::symlink_metadata(&current).map_err(|e| e.to_string())?;
        if (parts.peek().is_none() && !info.is_file())
            || info.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return Err(hint.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn plan(name: &str, unit: Unit) -> Plan {
        Plan::new(name, unit, "100", "9.95", "31").unwrap()
    }

    #[test]
    fn month_end_clamps_then_returns_to_the_configured_day_and_preserves_history() {
        let mut p = plan("Assistant", Unit::Requests);
        let leap_day = date("2024-02-29");
        p.entry(date("2024-02-28"), "19", leap_day, 1).unwrap();
        let before = p.cycle(date("2024-02-28"));
        assert_eq!(
            (before.start, before.reset, before.spent),
            (date("2024-01-31"), leap_day, Some(19))
        );
        let after = p.cycle(leap_day);
        assert_eq!(
            (after.start, after.reset, after.spent),
            (leap_day, date("2024-03-31"), None)
        );
        assert_eq!(after.latest, Some(date("2024-02-28")));
        p.entry(leap_day, "0", leap_day, 2).unwrap();
        assert_eq!(p.cycle(leap_day).spent, Some(0));
        assert_eq!(p.cycle(date("2025-02-28")).start, date("2025-02-28"));
    }

    #[test]
    fn totals_do_not_pool_overages_or_mix_dollars_with_missing_or_other_units() {
        let mut book = Ledger {
            plans: vec![
                plan("A", Unit::Usd),
                plan("B", Unit::Usd),
                plan("C", Unit::Usd),
                plan("D", Unit::Tokens),
            ],
        };
        let today = date("2025-01-09");
        let bytes = br#"[
            {"subscription":"A", "date":"2025-01-09", "used":"104.85"},
            {"subscription":"B", "date":"2025-01-09", "used":12.1},
            {"subscription":"D", "date":"2025-01-09", "used":75}
        ]"#;
        let changes = book.parse(bytes, today).unwrap();
        assert!(book.plans[0].days.is_empty());
        book.apply(&changes, 1);
        book.apply(&changes, 2);
        assert_eq!(
            book.totals(Unit::Usd, today),
            Totals {
                plans: 3,
                reported: 2,
                allowance: 20_000,
                spent: 11_695,
                remaining: 8_790,
            }
        );
        assert_eq!(book.totals(Unit::Tokens, today).spent, 75);
        assert_eq!(Unit::Usd.format(1_234_567), "$12,345.67");
        let too_precise =
            br#"[{"subscription":"B","date":"2025-01-09","used":12.10000000000000001}]"#;
        assert!(book.parse(too_precise, today).is_err());
    }

    #[test]
    fn malformed_and_ambiguous_imports_are_rejected_as_a_whole() {
        let book = Ledger {
            plans: vec![plan("Assistant", Unit::Requests)],
        };
        let today = date("2025-02-03");
        for invalid in [
            r#"{"subscription":"ASSISTANT","date":"2025-02-03","used":3}"#,
            r#"{"subscription":"Other","date":"2025-02-02","used":10}"#,
            r#"{"subscription":"Assistant","date":"2025-02-02","used":-1}"#,
            r#"{"subscription":"Assistant","date":"2025-02-04","used":0}"#,
            r#"{"subscription":"Assistant","date":"2025-02-02","used":1.2}"#,
            r#"{"subscription":"Assistant","date":"2025-02-02","used":99999999999999}"#,
        ] {
            let text = format!(
                r#"[{{"subscription":"Assistant","date":"2025-02-03","used":4}},{invalid}]"#
            );
            assert!(book.parse(text.as_bytes(), today).is_err());
        }
        assert!(Unit::Usd.parse("0.001").is_err());
        assert!(Unit::Usd.parse("NaN").is_err());
    }

    #[test]
    fn save_reload_and_edit_stay_within_an_isolated_fixture() {
        struct Fixture(std::path::PathBuf);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let create = |name: &str, bytes: &[u8]| {
            let path = std::env::current_dir()
                .unwrap()
                .join(format!(".pulse-ai-{name}-{}.json", std::process::id()));
            let mut file = File::create_new(&path).unwrap();
            let fixture = Fixture(path);
            file.write_all(bytes).unwrap();
            fixture
        };
        let input = br#"[{"subscription":"Assistant","date":"2025-02-03","used":42}]"#;
        let source = create("source", input);
        let fixture = create("ledger", b"");
        let today = date("2025-02-03");
        let mut book = Ledger::default();
        book.configure(None, plan("Assistant", Unit::Requests))
            .unwrap();
        let changes = book.preview(&source.0, today).unwrap();
        book.apply(&changes, 123);
        book.save(&fixture.0).unwrap();
        let mut loaded = Ledger::load(&fixture.0).unwrap();
        assert!(
            loaded
                .configure(None, plan("assistant", Unit::Usd))
                .is_err()
        );
        assert!(
            loaded
                .configure(Some(0), plan("Tokens", Unit::Tokens))
                .is_err()
        );
        loaded
            .configure(Some(0), plan("Renamed", Unit::Requests))
            .unwrap();
        assert_eq!(loaded.plans[0].cycle(today).spent, Some(42));
        assert_eq!(loaded.plans[0].updated, Some(123));
        loaded.plans[0].day = 0;
        assert!(loaded.save(&fixture.0).is_err());
        assert_eq!(Ledger::load(&fixture.0).unwrap().plans[0].name, "Assistant");
        assert_eq!(fs::read(&source.0).unwrap(), input);
    }
}
