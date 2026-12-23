//! 有界表达式解析与已确认的历史。仅在执行时保存，预览不落盘。
use crate::{
    runtime::storage::{DbResult, Store},
    Category, Hit,
};
struct Formula<'a>(&'a [u8]);
impl Formula<'_> {
    fn eat(&mut self, c: u8) -> bool {
        if self.0.first() == Some(&c) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn expr(&mut self, minimum: u8) -> Option<f64> {
        let negative = self.eat(b'-');
        let mut value = if self.eat(b'(') {
            let x = self.expr(0)?;
            self.eat(b')').then_some(x)?
        } else {
            let n = self
                .0
                .iter()
                .take_while(|c| c.is_ascii_digit() || **c == b'.')
                .count();
            let (num, rest) = self.0.split_at(n);
            self.0 = rest;
            std::str::from_utf8(num).ok()?.parse::<f64>().ok()?
        };
        if negative {
            value = -value
        }
        while let Some(&op) = self.0.first() {
            let p = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' | b'%' => 2,
                b'^' => 3,
                _ => break,
            };
            if p < minimum {
                break;
            }
            self.0 = &self.0[1..];
            let right = self.expr(p + u8::from(op != b'^'))?;
            value = match op {
                b'+' => value + right,
                b'-' => value - right,
                b'*' => value * right,
                b'/' => value / right,
                b'%' => value % right,
                _ => value.powf(right),
            };
        }
        value.is_finite().then_some(value)
    }
}
fn evaluate(input: &str) -> Option<String> {
    if input.len() > 512 || !input.is_ascii() {
        return None;
    }
    let compact = input.replace([' ', '\t'], "").replace("**", "^");
    let s = compact
        .trim_end_matches('=')
        .trim_end_matches(['+', '-', '*', '/', '^', '%']);
    if !s
        .strip_prefix('-')
        .unwrap_or(s)
        .contains(['+', '-', '*', '/', '^', '%', '('])
    {
        return None;
    }
    let mut parser = Formula(s.as_bytes());
    let n = parser.expr(0)?;
    if !parser.0.is_empty() {
        return None;
    }
    let v = format!("{n:.6}").parse::<f64>().ok()?;
    Some(if v == 0.0 { "0".into() } else { v.to_string() })
}

fn row(expr: String, value: String, history: bool) -> Hit {
    Hit {
        owner: "calculator".into(),
        identity: format!("{}-{expr}", if history { "history" } else { "current" }),
        title: format!("= {value}"),
        detail: expr,
        kind: if history {
            Category::History
        } else {
            Category::Instant
        },
        value,
        icon: if history {
            "history-line"
        } else {
            "calculator-line"
        }
        .into(),
    }
}
#[derive(uniffi::Object)]
pub struct Calculator(Store);
impl Calculator {
    pub fn answer(&self, q: &str) -> Option<Hit> {
        evaluate(q).map(|v| row(q.to_owned(), v, false))
    }
}
#[uniffi::export]
impl Calculator {
    #[uniffi::constructor]
    pub fn new(path: String) -> DbResult<Self> {
        Ok(Self(Store::open(
            path,
            "CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY, expr TEXT, value TEXT)",
        )?))
    }
    pub fn record(&self, expr: String, value: String) -> DbResult<()> {
        if evaluate(&expr).as_deref() != Some(value.as_str()) {
            return Ok(());
        }
        let tx = self.0.lock();
        tx.execute("INSERT INTO history(expr,value) SELECT ?1,?2 WHERE ?1 IS NOT (SELECT expr FROM history ORDER BY id DESC LIMIT 1)",[expr,value])?;
        tx.execute(
            "DELETE FROM history WHERE id NOT IN(SELECT id FROM history ORDER BY id DESC LIMIT 10)",
            [],
        )?;
        Ok(())
    }
    pub fn rows(&self, input: String) -> DbResult<Vec<Hit>> {
        let mut rows: Vec<_> = self.answer(input.trim()).into_iter().collect();
        let conn = self.0.lock();
        let mut stmt =
            conn.prepare_cached("SELECT id,expr,value FROM history ORDER BY id DESC LIMIT 10")?;
        for item in stmt.query_map([], |r| {
            let mut item = row(r.get(1)?, r.get(2)?, true);
            item.identity = r.get::<_, i64>(0)?.to_string();
            Ok(item)
        })? {
            rows.push(item?);
        }
        Ok(rows)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evaluates_expressions_and_rejects_invalid_or_standalone_numbers() {
        for (input, expected) in [
            ("1+2", Some("3")),
            ("10+20+30", Some("60")),
            ("10-3", Some("7")),
            ("100-50-25", Some("25")),
            ("3*4", Some("12")),
            ("2*3*4", Some("24")),
            ("10/2", Some("5")),
            ("100/4/5", Some("5")),
            ("10%3", Some("1")),
            ("20%7", Some("6")),
            ("2+3*4", Some("14")),
            ("10-6/2", Some("7")),
            ("2*3+4*5", Some("26")),
            ("2*3**2", Some("18")),
            ("2**3+1", Some("9")),
            ("2**3**2", Some("512")),
            ("(2+3)*4", Some("20")),
            ("(10-2)/2", Some("4")),
            ("((2+3))*((4-2))", Some("10")),
            ("2*(3+(4*5))", Some("46")),
            ("-5", None),
            ("-5+3", Some("-2")),
            ("3+-5", Some("-2")),
            ("3*-2", Some("-6")),
            ("(-3)*2", Some("-6")),
            ("-(2+3)", Some("-5")),
            ("0.5+0.5", Some("1")),
            ("1.5*2", Some("3")),
            ("123", None),
            ("3.14", None),
            ("10.0", None),
            ("5.000", None),
            ("-5", None),
            ("1+2", Some("3")),
            ("(5)", Some("5")),
            ("2^3", Some("8")),
            ("2^10", Some("1024")),
            ("1/0", None),
            ("10/(5-5)", None),
            ("", None),
            ("   ", None),
            ("abc", None),
            ("1+foo", None),
            ("eval(1)", None),
            ("(1+2", None),
            ("1+2)", None),
            ("((1+2)", None),
            ("+", None),
            ("*", None),
            ("1+", None),
            ("1+1+", Some("2")),
            ("3*4-", Some("12")),
            ("10/2/", Some("5")),
            ("2**3*", Some("8")),
            ("1+2+3+", Some("6")),
            ("1+1=", Some("2")),
            ("3*4=", Some("12")),
            ("2**3=", Some("8")),
            ("10/2==", Some("5")),
            ("1+1+=", Some("2")),
            ("1+1=2", None),
            ("=1+1", None),
            ("  1  +  2  ", Some("3")),
            ("1 + 2 * 3", Some("7")),
            ("2+3*4-6/2", Some("11")),
            ("(2+3)*(4-1)**2", Some("45")),
            ("100/4+3*2-1", Some("30")),
            ("3.2.1+1", None),
            ("1%0", None),
            ("1/3", Some("0.333333")),
        ] {
            assert_eq!(evaluate(input).as_deref(), expected, "{input}")
        }
    }
    #[test]
    fn history() {
        let c = Calculator::new(":memory:".into()).unwrap();
        for i in 0..24 {
            for _ in 0..2 {
                c.record(format!("{i}+1"), (i + 1).to_string()).unwrap();
            }
        }
        let rows = c.rows("1+2".into()).unwrap();
        assert_eq!(rows.len(), 11);
        assert_eq!(rows[1].value, "24");
        assert_eq!(rows[2].value, "23");
    }
}
