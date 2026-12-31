use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{Local, NaiveDate};
use rusty_pulse_engine::allowance::{Changes, Ledger, Plan, Unit};
use serde_json::{Value, json};
use std::{fs::OpenOptions, path::Path};

#[derive(Default)]
pub struct Notebook {
    pending: Option<(Vec<u8>, Changes)>,
    revision: Option<Vec<u8>>,
}

fn report(ledger: &Ledger, today: NaiveDate) -> Value {
    let plans = ledger.plans.iter().map(|p| {
        let unit = p.unit;
        let cycle = p.cycle(today);
        let value = |amount: Option<u64>| amount.map(|n| unit.format(n)).unwrap_or_else(|| "N/A".into());
        json!({
            "name": p.name, "unit": unit.name(), "limit": unit.input(p.allowance),
            "allowance":unit.format(p.allowance), "fee": Unit::Usd.input(p.fee), "day":p.day,
            "start":cycle.start,"reset":cycle.reset, "spent":value(cycle.spent),
            "remaining":value(cycle.spent.map(|v|p.allowance.saturating_sub(v))),
            "overage":value(cycle.spent.map(|v|v.saturating_sub(p.allowance))),
            "latest":cycle.latest, "updated":p.updated,
            "records":p.days.len(), "age":cycle.latest.map(|day|(today-day).num_days()),
            "percent":cycle.spent.map(|used| used as f64 * 100. / p.allowance as f64),
            "days":p.days.iter().rev().take(31).map(|(d,v)|(d,unit.input(*v))).collect::<Vec<_>>()
        })
    }).collect::<Vec<_>>();
    let totals = Unit::ALL
        .into_iter()
        .filter_map(|unit| {
            let sums = ledger.totals(unit, today);
            (sums.plans > 0).then(|| {
                let display = |n| {
                    if sums.reported > 0 {
                        unit.format(n)
                    } else {
                        "N/A".into()
                    }
                };
                format!(
                    "{}  •  {} of {} reported  •  {} of {} used  •  {} left",
                    unit.name(),
                    sums.reported,
                    sums.plans,
                    display(sums.spent),
                    display(sums.allowance),
                    display(sums.remaining)
                )
            })
        })
        .collect::<Vec<_>>();
    json!({"plans":plans,"totals":totals,"today":today,
        "fees":Unit::Usd.format(ledger.plans.iter().map(|p| p.fee).sum())})
}

impl Notebook {
    pub fn handle(&mut self, path: &Path, request: &Value) -> Result<Value> {
        if request["action"] == "discard" {
            self.pending = None;
            return Ok(Value::Null);
        }
        let command = request["action"]
            .as_str()
            .context("Choose a subscription action")?;
        let _guard = if matches!(
            command,
            "configure" | "entry" | "remove" | "clear" | "apply"
        ) {
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))?;
            file.try_lock()
                .context("Another Pulse window is saving subscriptions. Try again.")?;
            Some(file)
        } else {
            None
        };
        let mut ledger =
            Ledger::load(path).map_err(|e| anyhow!("Cannot load the local subscriptions: {e}"))?;
        let version = serde_json::to_vec(&ledger)?;
        let now = Local::now();
        let today = now.date_naive();
        let field = |key: &str| request[key].as_str().context("Missing plan information");
        let index = || -> Result<_> {
            let name = field("original")?;
            ledger
                .plans
                .iter()
                .position(|p| p.name == name)
                .context("Choose a current subscription")
        };
        if !matches!(command, "list" | "review" | "apply") {
            ensure!(
                self.revision.as_ref() == Some(&version),
                "Subscriptions changed. Refresh and review your entries before saving."
            );
        }
        match command {
            "list" => {}
            "review" => {
                self.pending = None;
                let [source] = request["inputs"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                else {
                    bail!("Choose one local daily usage JSON file at a time")
                };
                let source = Path::new(source.as_str().context("Choose a JSON file")?);
                ensure!(
                    crate::store::local(source),
                    "Choose one local usage JSON file."
                );
                let changes = ledger.preview(source, today).map_err(anyhow::Error::msg)?;
                let preview = changes
                    .iter()
                    .map(|(&i, days)| {
                        let p = &ledger.plans[i];
                        let previous = days.keys().filter_map(|d| p.days.get(d));
                        let replacements = previous.clone().count();
                        let before = if replacements == 0 {
                            "No matching days".to_owned()
                        } else {
                            p.unit.format(previous.sum())
                        };
                        format!(
                            "{}   •   {} days, {} replacements\n{} – {}   •   {}\nPrevious total: {before}   •   Incoming: {}",
                            p.name,
                            days.len(),
                            replacements,
                            days.first_key_value().unwrap().0,
                            days.last_key_value().unwrap().0,
                            p.unit.name(),
                            p.unit.format(days.values().sum())
                        )
                    })
                    .collect::<Vec<_>>();
                self.pending = Some((version, changes));
                return Ok(json!(preview));
            }
            "configure" => {
                let unit = Unit::ALL
                    .into_iter()
                    .find(|u| Some(u.name()) == request["unit"].as_str())
                    .context("Choose a billing unit")?;
                let plan = Plan::new(
                    field("name")?,
                    unit,
                    field("limit")?,
                    field("fee")?,
                    field("day")?,
                )
                .map_err(anyhow::Error::msg)?;
                let old = if request["original"].is_null() {
                    None
                } else {
                    Some(index()?)
                };
                ledger.configure(old, plan).map_err(anyhow::Error::msg)?;
            }
            "entry" | "previous" => {
                let id = index()?;
                let date = field("date")?
                    .trim()
                    .parse()
                    .context("Use a date such as 2026-04-07")?;
                if command == "previous" {
                    let plan = &ledger.plans[id];
                    return Ok(json!(plan.days.get(&date).map(|&n| plan.unit.format(n))));
                }
                ledger.plans[id]
                    .entry(date, field("used")?, today, now.timestamp())
                    .map_err(anyhow::Error::msg)?;
            }
            "clear" | "remove" | "apply" => {
                ensure!(
                    request["confirmed"] == true,
                    "Please review and confirm this change"
                );
                if command == "apply" {
                    let (reviewed, changes) = self
                        .pending
                        .as_ref()
                        .context("Review a daily usage file first")?;
                    ensure!(
                        *reviewed == version,
                        "The subscription list changed. Review the file again."
                    );
                    ledger.apply(changes, now.timestamp());
                } else {
                    let id = index()?;
                    if command == "remove" {
                        ledger.plans.remove(id);
                    } else {
                        ledger.plans[id].days.clear();
                        ledger.plans[id].updated = None;
                    }
                }
            }
            _ => bail!("Unknown usage action"),
        }
        if command != "list" {
            ledger.save(path).map_err(anyhow::Error::msg)?;
            self.pending = None;
        }
        self.revision = Some(serde_json::to_vec(&ledger)?);
        Ok(report(&ledger, today))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_review_requires_one_file_and_never_applies_until_confirmed() -> Result<()> {
        let fixture = tempfile::tempdir_in(std::env::current_dir()?)?;
        let path = fixture.path().join("usage.json");
        let source = fixture.path().join("source.json");
        std::fs::write(
            &source,
            r#"[{"subscription":"Service","date":"2025-02-01","used":2.10}]"#,
        )?;
        let mut book = Notebook::default();
        book.handle(&path, &json!({"action":"list"}))?;
        book.handle(&path,&json!({"action":"configure","name":"Service","unit":"USD","fee":"0","day":"2","limit":"50"}))?;
        assert!(
            book.handle(&path, &json!({"action":"review","inputs":[source,source]}))
                .is_err()
        );
        let review = book.handle(&path, &json!({"action":"review","inputs":[source]}))?;
        assert!(review[0].as_str().unwrap().contains("$2.10"));
        assert!(book.handle(&path, &json!({"action":"apply"})).is_err());
        assert!(Ledger::load(&path).unwrap().plans[0].days.is_empty());
        book.handle(&path, &json!({"action":"discard"}))?;
        assert!(
            book.handle(&path, &json!({"action":"apply","confirmed":true}))
                .is_err()
        );
        book.handle(&path, &json!({"action":"review","inputs":[source]}))?;
        let result = book.handle(&path, &json!({"action":"apply","confirmed":true}))?;
        assert_eq!(result["plans"][0]["days"][0][1], "2.10");
        assert!(
            book.handle(&path, &json!({"action":"apply","confirmed":true}))
                .is_err()
        );
        std::fs::write(
            &source,
            r#"[{"subscription":"service","date":"2025-02-01","used":"1.20"}]"#,
        )?;
        let second = book.handle(&path, &json!({"action":"review","inputs":[source]}))?;
        let line = second[0].as_str().unwrap();
        assert!(line.contains("Previous total: $2.10") && line.contains("Incoming: $1.20"));
        Ok(())
    }

    #[test]
    fn correction_shows_previous_total_and_rejects_stale_or_overlapping_writes() -> Result<()> {
        let fixture = tempfile::tempdir_in(".")?;
        let path = fixture.path().join("plans.json");
        let mut book = Notebook::default();
        book.handle(&path, &json!({"action":"list"}))?;
        book.handle(&path,&json!({"action":"configure","name":"Local","unit":"Requests","fee":"0","day":"1","limit":"100"}))?;
        let mut other = Notebook::default();
        other.handle(&path, &json!({"action":"list"}))?;
        let mut request =
            json!({"action":"previous","date":" 2025-01-01 ","original":"Local","used":"9"});
        assert!(book.handle(&path, &request)?.is_null());
        request["action"] = json!("entry");
        book.handle(&path, &request)?;
        request["used"] = json!("72");
        assert!(other.handle(&path, &request).is_err());
        let lock = OpenOptions::new()
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;
        assert!(book.handle(&path, &request).is_err());
        drop(lock);
        request["action"] = json!("previous");
        assert_eq!(book.handle(&path, &request)?, "9");
        Ok(())
    }
}
