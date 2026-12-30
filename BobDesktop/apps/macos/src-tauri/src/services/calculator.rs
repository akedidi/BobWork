//! Bounded arithmetic only: no identifiers, calls, filesystem, or shell access.
use serde_json::{json, Value};

pub fn calculate(expression: &str) -> Result<Value, String> {
    if expression.is_empty() || expression.len() > 512 || !expression.is_ascii() {
        return Err("Use at most 512 ASCII characters of numeric arithmetic.".into());
    }
    let mut parser = Parser {
        input: expression.as_bytes(),
        pos: 0,
        depth: 0,
    };
    let value = parser.sum()?;
    parser.space();
    if parser.pos != parser.input.len() || !value.is_finite() || value.abs() > 1e15 {
        return Err("Only finite numeric arithmetic (+ - * / parentheses) is supported.".into());
    }
    Ok(
        json!({"expression":expression,"value":value,"rounded2":(value*100.0).round()/100.0,"arithmeticOnly":true}),
    )
}
struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
    depth: u8,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self
            .input
            .get(self.pos)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.pos += 1;
        }
    }
    fn take(&mut self, token: u8) -> bool {
        self.space();
        if self.input.get(self.pos) == Some(&token) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn sum(&mut self) -> Result<f64, String> {
        let mut value = self.product()?;
        loop {
            if self.take(b'+') {
                value += self.product()?;
            } else if self.take(b'-') {
                value -= self.product()?;
            } else {
                return Ok(value);
            }
        }
    }
    fn product(&mut self) -> Result<f64, String> {
        let mut value = self.atom()?;
        loop {
            if self.take(b'*') {
                value *= self.atom()?;
            } else if self.take(b'/') {
                let divisor = self.atom()?;
                if divisor == 0.0 {
                    return Err("Division by zero.".into());
                }
                value /= divisor;
            } else {
                return Ok(value);
            }
        }
    }
    fn atom(&mut self) -> Result<f64, String> {
        self.depth += 1;
        if self.depth > 16 {
            return Err("Expression is nested too deeply.".into());
        }
        let value = if self.take(b'-') {
            -self.atom()?
        } else if self.take(b'+') {
            self.atom()?
        } else if self.take(b'(') {
            let value = self.sum()?;
            if !self.take(b')') {
                return Err("Missing closing parenthesis.".into());
            }
            value
        } else {
            self.space();
            let start = self.pos;
            while self
                .input
                .get(self.pos)
                .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
            {
                self.pos += 1;
            }
            std::str::from_utf8(&self.input[start..self.pos])
                .ok()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|n| n.is_finite())
                .ok_or("Expected a decimal number.".to_string())?
        };
        self.depth -= 1;
        Ok(value)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verifies_business_totals_discounts_and_budget_gaps() {
        for (expression, expected) in [
            ("800+28*75+600", 3500.0),
            ("800+28*75+600-3200", 300.0),
            ("35*30*12*(1-10/100)+1200", 12540.0),
            ("(35-20)*30*12*(1-10/100)", 4860.0),
            ("-(2+3)*4/2", -10.0),
        ] {
            assert_eq!(calculate(expression).unwrap()["value"], expected);
        }
    }
    #[test]
    fn exposes_full_precision_and_separate_currency_rounding() {
        let result = calculate("(3200-800-600)/28").unwrap();
        assert!((result["value"].as_f64().unwrap() - 64.28571428571429).abs() < 1e-10);
        assert_eq!(calculate("0.1+0.2").unwrap()["rounded2"], 0.3);
    }
    #[test]
    fn rejects_code_nonfinite_values_and_unbounded_nesting() {
        for expression in [
            "1/0",
            "NaN",
            "inf",
            "2**1000000",
            "__import__('os')",
            "1;rm -rf /",
            "1+2 garbage",
            "(1+2",
            "1e999",
            "1,000+2",
        ] {
            assert!(calculate(expression).is_err(), "{expression}");
        }
        assert!(calculate(&"(".repeat(500)).is_err());
        assert!(calculate(&"1".repeat(513)).is_err());
    }
}
