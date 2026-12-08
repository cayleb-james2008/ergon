//! A growth experiment's numbers, worked out by Ergon from the person's own data. The model says
//! which rows belong to an idea; it never gets to say what the number is.

use crate::auth::Role;
use crate::Config;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug)]
pub struct Measured {
    pub value: f64,
    /// Rows the number was worked out from.
    pub rows: usize,
    /// Matching rows left out because the column held no number ("n/a", blank).
    pub skipped: usize,
}

/// Lowercase letters and digits only, so "QR-Receipt " and "qr receipt" are the same thing in a messy export.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn cell_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// The columns and rows behind `spec`: a workspace file (`path`, `sheet`) or imported company data (`source`).
pub(crate) fn rows(cfg: &Config, root: &Path, role: Role, spec: &Value) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    if let Some(source) = spec["source"].as_str() {
        if !role.can_manage_clients() {
            return Err("forbidden: role cannot read imported company data".into());
        }
        let source = crate::import::clean_source(source)?;
        let columns: Vec<String> = crate::import::meta(root, &source)
            .and_then(|m| serde_json::from_value(m["columns"].clone()).ok())
            .ok_or_else(|| format!("no imported data called '{source}'"))?;
        let file = std::fs::File::open(crate::import::dir(root).join(format!("{source}.jsonl"))).map_err(|_| format!("no imported data called '{source}'"))?;
        let rows = BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str::<Value>(&l).ok())
            .map(|o| columns.iter().map(|c| cell_text(&o[c.as_str()])).collect())
            .collect();
        return Ok((columns, rows));
    }
    let path = spec["path"].as_str().ok_or("measure needs a \"path\" (a file) or a \"source\" (imported data)")?;
    let t = crate::tables::load_table(cfg, path, spec["sheet"].as_str())?;
    Ok((t.columns, t.rows))
}

fn column(columns: &[String], name: &str) -> Result<usize, String> {
    columns
        .iter()
        .position(|c| plain(c) == plain(name))
        .ok_or_else(|| format!("there is no column '{name}'. Columns: {}", columns.join(", ")))
}

/// The same operators as query_table, so what a model learned there works here.
fn op_name(op: &str) -> Option<&'static str> {
    Some(match op.trim().to_ascii_lowercase().as_str() {
        "eq" | "=" | "==" | "in" => "eq",
        "ne" | "neq" | "!=" | "<>" => "ne",
        "contains" => "contains",
        "number" => "number",
        "gt" | ">" => "gt",
        "gte" | ">=" => "gte",
        "lt" | "<" => "lt",
        "lte" | "<=" => "lte",
        _ => return None,
    })
}

/// What normal rows had to meet applies to an idea's rows too, unless the idea picks on that column itself:
/// "completed only" must not be asked of one side. A blank or "none" means "without the idea" and stays on normal.
pub fn like_for_like(pick: &Value, normal: &Value) -> Value {
    let mut all = pick.as_array().cloned().unwrap_or_default();
    let named: Vec<String> = all.iter().filter_map(|f| f["col"].as_str()).map(plain).collect();
    for f in normal.as_array().into_iter().flatten() {
        if !named.contains(&plain(f["col"].as_str().unwrap_or(""))) && !matches!(plain(&cell_text(&f["value"])).as_str(), "" | "none") {
            all.push(f.clone());
        }
    }
    Value::Array(all)
}

/// `where`: [{"col", "value", "op"?}], eq by default. A list of values means any of them.
fn filters(columns: &[String], list: &Value) -> Result<Vec<(usize, String, Vec<String>)>, String> {
    let Some(list) = list.as_array() else {
        return if list.is_null() { Ok(Vec::new()) } else { Err("\"where\" is a list of {\"col\", \"value\"}".into()) };
    };
    list.iter()
        .map(|f| {
            let col = column(columns, f["col"].as_str().ok_or("each filter needs a \"col\"")?)?;
            let asked = f["op"].as_str().unwrap_or("eq");
            let op = op_name(asked).ok_or_else(|| format!("unknown filter op '{asked}' (eq, in, neq, contains, gt, gte, lt, lte, number)"))?.to_string();
            let values = match &f["value"] {
                Value::Array(a) => a.iter().map(cell_text).collect(),
                v => vec![cell_text(v)],
            };
            Ok((col, op, values))
        })
        .collect()
}

fn keeps(cell: &str, op: &str, value: &str) -> bool {
    // shortcut: ranges compare numbers, else text, so dates only order when written YYYY-MM-DD.
    let order = || match (crate::import::number(cell), crate::import::number(value)) {
        (Some(a), Some(b)) if !value.trim().trim_start_matches('-').contains('-') => a.partial_cmp(&b),
        // "n/a" is neither more nor less than a number.
        (None, Some(_)) if !cell.contains(|c: char| c.is_ascii_digit()) => None,
        _ => Some(cell.trim().cmp(value.trim())),
    };
    match op {
        "contains" => !plain(value).is_empty() && plain(cell).contains(&plain(value)),
        "number" => crate::import::number(cell).is_some(),
        "gt" => order().is_some_and(|o| o.is_gt()),
        "gte" => order().is_some_and(|o| o.is_ge()),
        "lt" => order().is_some_and(|o| o.is_lt()),
        "lte" => order().is_some_and(|o| o.is_le()),
        _ => (plain(cell) == plain(value)) == (op == "eq"),
    }
}

/// Count, total or average the rows of `spec` that pass its own `where` and `pick`. With `per`, the figure is
/// worked out for each value of that column first (each week, say) and then averaged.
pub fn measure(cfg: &Config, root: &Path, role: Role, spec: &Value, pick: &Value) -> Result<Measured, String> {
    measure_without(cfg, root, role, spec, pick, &[])
}

/// `measure`, leaving out every row that one of the `claimed` filter lists picks.
pub fn measure_without(cfg: &Config, root: &Path, role: Role, spec: &Value, pick: &Value, claimed: &[Value]) -> Result<Measured, String> {
    let func = spec["fn"].as_str().unwrap_or("avg");
    if !["count", "sum", "avg"].contains(&func) {
        return Err(format!("measure \"fn\" is count, sum or avg, not '{func}'"));
    }
    let (columns, rows) = rows(cfg, root, role, spec)?;
    let col = if func == "count" { None } else { Some(column(&columns, spec["col"].as_str().ok_or("measure needs the number column in \"col\"")?)?) };
    let per = spec["per"].as_str().map(|p| column(&columns, p)).transpose()?;
    let mut all = filters(&columns, &spec["where"])?;
    all.extend(filters(&columns, pick)?);
    let claimed = claimed.iter().map(|c| filters(&columns, c)).collect::<Result<Vec<_>, _>>()?;

    let mut groups = std::collections::BTreeMap::<String, (f64, usize)>::new();
    let mut skipped = 0;
    for row in &rows {
        let cell = |i: usize| row.get(i).map(String::as_str).unwrap_or("");
        let passes = |set: &[(usize, String, Vec<String>)]| set.iter().all(|(c, op, values)| if op == "ne" { values.iter().all(|v| keeps(cell(*c), op, v)) } else { values.iter().any(|v| keeps(cell(*c), op, v)) });
        if !passes(&all) || claimed.iter().any(|set| passes(set)) {
            continue;
        }
        let amount = match col {
            None => 1.0,
            Some(c) => match crate::import::number(cell(c)) {
                Some(n) => n,
                None => {
                    skipped += 1;
                    continue;
                }
            },
        };
        let g = groups.entry(per.map(|p| plain(cell(p))).unwrap_or_default()).or_default();
        g.0 += amount;
        g.1 += 1;
    }
    let counted: usize = groups.values().map(|g| g.1).sum();
    if counted == 0 {
        return Err("no rows with a number match those filters".into());
    }
    let one = |(total, n): &(f64, usize)| if func == "avg" { total / *n as f64 } else { *total };
    let value = groups.values().map(one).sum::<f64>() / groups.len() as f64;
    Ok(Measured { value: (value * 100.0).round() / 100.0, rows: counted, skipped })
}

/// What a table holds in a few lines: a column with few values lists them, so a model can name rows without looking the data up first.
pub fn profile(cfg: &Config, root: &Path, role: Role, spec: &Value) -> Result<String, String> {
    let (columns, rows) = rows(cfg, root, role, spec)?;
    let mut out = format!("{} rows. Columns:", rows.len());
    for (i, name) in columns.iter().enumerate().take(14) {
        let mut seen: Vec<(String, String, usize)> = Vec::new(); // plain spelling, as written, how many
        let mut many = false;
        for row in &rows {
            let cell = row.get(i).map_or("", |c| c.trim());
            let key = plain(cell);
            match seen.iter().position(|s| s.0 == key) {
                Some(k) => seen[k].2 += 1,
                None if seen.len() < 12 => seen.push((key, cell.to_string(), 1)),
                None => {
                    many = true;
                    break;
                }
            }
        }
        let shown = |s: &(String, String, usize)| if s.1.is_empty() { "(blank)".to_string() } else { s.1.clone() };
        out.push_str(&if many {
            format!("\n- {name}: many different values, for example {}", seen.iter().take(3).map(shown).collect::<Vec<_>>().join(", "))
        } else {
            format!("\n- {name}: {}", seen.iter().map(|s| format!("{} ({})", shown(s), s.2)).collect::<Vec<_>>().join(", "))
        });
    }
    Ok(out)
}

/// A number someone reported next to the data's own. Rounding is allowed; anything else is refused.
pub fn agrees(reported: &Value, measured: &Measured) -> Result<(), String> {
    let Some(said) = reported.as_f64() else { return Ok(()) };
    if (said - measured.value).abs() <= (measured.value.abs() * 0.01).max(0.01) {
        return Ok(());
    }
    Err(format!("Not recorded: you reported {said}, but the data says {} (from {} rows). Ergon records only the data's number; leave yours out.", measured.value, measured.rows))
}

/// Filters in words, so a person can see which rows a number came from.
pub fn picked(list: &Value) -> String {
    let each: Vec<String> = list.as_array().into_iter().flatten().map(|f| {
        let op = match op_name(f["op"].as_str().unwrap_or("eq")) {
            Some("ne") => "is not",
            Some("contains") => "contains",
            Some("number") => return format!("{} is a number", f["col"].as_str().unwrap_or("?")),
            Some("gt") => "is over",
            Some("gte") => "is at least",
            Some("lt") => "is under",
            Some("lte") => "is at most",
            _ => "is",
        };
        let value = match &f["value"] {
            // Models list every spelling they saw; matching ignores case and spacing, so say each once.
            Value::Array(a) => {
                let mut seen = std::collections::HashSet::new();
                a.iter().map(cell_text).filter(|v| seen.insert(plain(v))).map(|v| v.trim().to_string()).collect::<Vec<_>>().join(" or ")
            }
            v => cell_text(v),
        };
        format!("{} {op} {}", f["col"].as_str().unwrap_or("?"), if value.is_empty() { "blank".to_string() } else { value })
    }).collect();
    each.join(" and ")
}

/// How a number was worked out, in words for the card.
pub fn in_words(spec: &Value) -> String {
    let what = match (spec["fn"].as_str().unwrap_or("avg"), spec["col"].as_str()) {
        ("count", _) => "the number of rows".to_string(),
        ("sum", Some(c)) => format!("the total of {c}"),
        (_, c) => format!("the average {}", c.unwrap_or("value")),
    };
    let per = spec["per"].as_str().map(|p| format!(" per {p}")).unwrap_or_default();
    let from = spec["path"].as_str().or(spec["source"].as_str()).unwrap_or("the data");
    let only = picked(&spec["where"]);
    let only = if only.is_empty() { only } else { format!(", only rows where {only}") };
    format!("{what}{per} in {from}{only}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_messy_export_is_counted_the_way_a_person_would() {
        let dir = std::env::temp_dir().join(format!("ergon-measure-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("orders.csv"),
            "Order Total,Promo,Status,Week\n\"$1,200.00\",QR Receipt,Completed,40\n800,qr-receipt ,completed,41\nn/a,QR RECEIPT,Completed,41\n(50.00),qr receipt,VOID,41\n\"100,50\",,completed,40\n",
        )
        .unwrap();
        let cfg = Config { data_dir: dir.clone(), workspace_dir: dir.clone(), memory_path: dir.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        let spec = json!({"path": "orders.csv", "fn": "avg", "col": "order total", "where": [{"col": "Status", "value": "completed"}]});
        let run = |spec: &Value, pick: Value| measure(&cfg, &dir, Role::Admin, spec, &pick);
        let qr = run(&spec, json!([{"col": "Promo", "value": "QR receipt"}])).unwrap();
        assert_eq!((qr.value, qr.rows, qr.skipped), (1000.0, 2, 1));
        assert_eq!(run(&spec, json!([{"col": "Promo", "value": ""}])).unwrap().value, 100.5);
        let weekly = json!({"path": "orders.csv", "fn": "count", "per": "Week"});
        assert_eq!(run(&weekly, json!(null)).unwrap().value, 2.5);
        let either = run(&spec, json!([{"col": "Promo", "op": "in", "value": ["qr receipt", "none such"]}, {"col": "order total", "op": ">", "value": 900}])).unwrap();
        assert_eq!((either.value, either.rows), (1200.0, 1));
        // The "leave non-numbers out" filter query_table suggests means the same here, and reads plainly.
        let numbers = run(&spec, json!([{"col": "order total", "op": "number"}])).unwrap();
        assert_eq!((numbers.rows, numbers.skipped), (3, 0));
        assert_eq!(picked(&json!([{"col": "Total", "op": "number"}, {"col": "Promo", "value": ["QR", "qr ", "Qr", "flyer"]}])), "Total is a number and Promo is QR or flyer");
        // "Normal" can be asked to leave out whatever the ideas claimed.
        let claimed = [json!([{"col": "Promo", "value": "qr receipt"}])];
        let rest = measure_without(&cfg, &dir, Role::Admin, &spec, &json!([]), &claimed).unwrap();
        assert_eq!((rest.value, rest.rows), (100.5, 1));
        // The real model asked for "completed" on normal rows only; the idea's rows must meet it too.
        let normal = json!([{"col": "Status", "value": "completed"}, {"col": "Promo", "value": ""}]);
        let fair = like_for_like(&json!([{"col": "promo", "value": "qr receipt"}]), &normal);
        assert_eq!(run(&json!({"path": "orders.csv", "fn": "count"}), fair).unwrap().rows, 3);
        assert!(run(&spec, json!([{"col": "Promo", "value": "poster"}])).unwrap_err().contains("no rows"));
        assert!(run(&spec, json!([{"col": "Campaign", "value": "x"}])).unwrap_err().contains("Columns:"));
        assert_eq!(in_words(&spec), "the average order total in orders.csv, only rows where Status is completed");
        let seen = profile(&cfg, &dir, Role::Admin, &json!({"path": "orders.csv"})).unwrap();
        assert!(seen.starts_with("5 rows.") && seen.contains("- Promo: QR Receipt (4), (blank) (1)") && seen.contains("- Status: Completed (4), VOID (1)"), "{seen}");
        assert!(agrees(&json!(1000.4), &qr).is_ok() && agrees(&Value::Null, &qr).is_ok());
        assert!(agrees(&json!(1400), &qr).unwrap_err().contains("the data says 1000"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
