//! Numbers as the user writes them, and the calculator of the search.

/// The signs in numbers, from the settings of Windows.
#[derive(Clone, Debug)]
pub struct Numbers {
    pub decimal: String,
    pub group: String,
}

impl Numbers {
    /// With at most (or exactly) this many decimals.
    pub fn write(&self, value: f64, decimals: usize, exactly: bool, groups: bool) -> String {
        let text = format!("{:.decimals$}", value.abs());
        let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
        let part = if exactly {
            part
        } else {
            part.trim_end_matches('0')
        };
        let mut out = String::new();
        let zero = text.chars().all(|c| matches!(c, '0' | '.'));
        if value < 0.0 && !zero {
            out.push('-');
        }
        for (i, c) in whole.chars().enumerate() {
            if groups && i > 0 && (whole.len() - i) % 3 == 0 {
                out.push_str(&self.group);
            }
            out.push(c);
        }
        if !part.is_empty() {
            out.push_str(&self.decimal);
            out.push_str(part);
        }
        out
    }

    /// Up to four decimals, small numbers with four digits that matter.
    pub fn short(&self, value: f64) -> String {
        let a = value.abs();
        if a == 0.0 || a >= 0.001 {
            return self.write(value, if a >= 1000.0 { 2 } else { 4 }, false, true);
        }
        let power = a.log10().floor() as i32;
        if power >= -5 {
            return self.write(value, (3 - power) as usize, false, true);
        }
        let digits = self.write(value / 10f64.powi(power), 3, false, false);
        format!("{digits}E-{:02}", -power)
    }
}

/// `2 + 3 * (4 - 1)`; None when the text is something else, like a date or a phone number.
pub fn calculate(text: &str) -> Option<f64> {
    let known = |c: char| c.is_ascii_digit() || c.is_whitespace() || ".,+-*/()%x×÷".contains(c);
    if text.chars().count() < 3 || !text.chars().all(known) || !has_operator(text) {
        return None;
    }
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    // "1 2" is not a number
    let words: Vec<&str> = text.split_whitespace().collect();
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let broken = |w: &[&str]| digit(w[0].chars().last()) && digit(w[1].chars().next());
    if words.windows(2).any(broken) {
        return None;
    }
    let mut p = Parser(&chars);
    let value = p.sum()?;
    (p.0.is_empty() && value.is_finite()).then_some(value)
}

/// An operator between two numbers. A minus needs spaces around it: 2024-10 is no expression.
fn has_operator(text: &str) -> bool {
    if text
        .find('(')
        .zip(text.rfind(')'))
        .is_some_and(|(a, b)| a < b)
    {
        return true;
    }
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|i| {
        let before = chars[..i].iter().rev().find(|c| !c.is_whitespace());
        let after = chars[i + 1..].iter().find(|c| !c.is_whitespace());
        let digit = |c: Option<&char>| c.is_some_and(char::is_ascii_digit);
        let space = |c: Option<&char>| c.is_some_and(|c| c.is_whitespace());
        match chars[i] {
            '+' | '*' | '/' | '%' | 'x' | '×' | '÷' => {
                digit(before) && (digit(after) || after == Some(&'('))
            }
            '-' => {
                let spaces = i > 0 && space(chars.get(i - 1)) && space(chars.get(i + 1));
                spaces && digit(before) && digit(after)
            }
            _ => false,
        }
    })
}

struct Parser<'a>(&'a [char]);

impl Parser<'_> {
    fn take(&mut self, signs: &str) -> Option<char> {
        let c = *self.0.first()?;
        signs.contains(c).then(|| {
            self.0 = &self.0[1..];
            c
        })
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        while let Some(sign) = self.take("+-") {
            let next = self.product()?;
            value += if sign == '+' { next } else { -next };
        }
        Some(value)
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.single()?;
        while let Some(sign) = self.take("*x×/÷%") {
            let next = self.single()?;
            match sign {
                '/' | '÷' => value /= next,
                '%' => value %= next,
                _ => value *= next,
            }
        }
        Some(value)
    }

    fn single(&mut self) -> Option<f64> {
        match self.take("+-(") {
            Some('+') => return self.single(),
            Some('-') => return self.single().map(|v| -v),
            Some(_) => {
                let value = self.sum()?;
                return self.take(")").map(|_| value);
            }
            None => {}
        }
        let digit = |c: &char| c.is_ascii_digit() || matches!(c, '.' | ',');
        let end = self.0.iter().position(|c| !digit(c));
        let (number, rest) = self.0.split_at(end.unwrap_or(self.0.len()));
        self.0 = rest;
        let text: String = number.iter().collect();
        text.replace(',', ".").parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        for (text, value) in [
            ("1+1", 2.0),
            ("2 + 3 * (4 - 1)", 11.0),
            ("2,5 x 4", 10.0),
            ("7/2", 3.5),
            ("(-2 * -3)", 6.0),
            ("10 % 4", 2.0),
            ("10 - 4", 6.0),
        ] {
            assert_eq!(calculate(text), Some(value), "{text}");
        }
        for text in [
            "2024-10", "123", "1/0", "1+", "10%", "1 2 + 3", "a+b", "()", "(+)", "1.2.3+1",
        ] {
            assert_eq!(calculate(text), None, "{text}");
        }
    }

    #[test]
    fn written_as_the_user_does() {
        let n = Numbers {
            decimal: ",".into(),
            group: " ".into(),
        };
        assert_eq!(n.short(1234567.891), "1 234 567,89");
        assert_eq!(n.short(-0.5), "-0,5");
        assert_eq!(n.short(0.00012345), "0,0001234");
        assert_eq!(n.short(0.0000001), "1E-07");
        assert_eq!(n.write(5.0, 2, true, true), "5,00");
        assert_eq!(n.write(-0.001, 2, false, true), "0");
    }
}
