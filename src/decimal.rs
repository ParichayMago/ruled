//! Exact decimal adding, subtracting and multiplying of cell values.
//!
//! Values are kept as `f64`, which can't hold most amounts of pence exactly
//! (0.1 is really 0.1000000000000000055…), so adding them in binary drifts:
//! 150227.88 + 193721.17 + 82269.65 comes out as 426218.7000000001. Instead,
//! each value is read back as the shortest decimal that turns into it, which
//! for a typed amount is what was typed, and the decimals are combined
//! exactly. An `f64` shows any decimal of up to 15 significant digits
//! unchanged, so an exact answer that short is used as it is; a longer one,
//! such as a sum of thirds, is worked out in binary as before.

const EXACT_DIGITS: u32 = 15;

/// `digits × 10^exponent`.
#[derive(Debug, Clone, Copy)]
struct Decimal {
    digits: i128,
    exponent: i32,
}

impl Decimal {
    fn from_f64(n: f64) -> Option<Decimal> {
        if !n.is_finite() {
            return None;
        }
        // The shortest form that reads back as `n`, such as "-1.5022788e5".
        let s = format!("{n:e}");
        let (mantissa, exponent) = s.split_once('e')?;
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        Some(Decimal {
            digits: format!("{whole}{fraction}").parse().ok()?,
            exponent: exponent.parse::<i32>().ok()? - fraction.len() as i32,
        })
    }

    /// The nearest `f64`, if it shows this decimal exactly.
    fn to_f64(self) -> Option<f64> {
        let mut d = self;
        while d.digits != 0 && d.digits % 10 == 0 {
            d.digits /= 10;
            d.exponent += 1;
        }
        if d.digits.unsigned_abs().checked_ilog10().unwrap_or(0) >= EXACT_DIGITS {
            return None;
        }
        format!("{}e{}", d.digits, d.exponent).parse().ok()
    }

    /// The digits for this value written with the given, smaller, exponent.
    fn digits_at(self, exponent: i32) -> Option<i128> {
        let shift = u32::try_from(self.exponent.checked_sub(exponent)?).ok()?;
        10i128.checked_pow(shift)?.checked_mul(self.digits)
    }

    fn add(self, other: Decimal) -> Option<Decimal> {
        let exponent = self.exponent.min(other.exponent);
        Some(Decimal {
            digits: self
                .digits_at(exponent)?
                .checked_add(other.digits_at(exponent)?)?,
            exponent,
        })
    }

    fn mul(self, other: Decimal) -> Option<Decimal> {
        Some(Decimal {
            digits: self.digits.checked_mul(other.digits)?,
            exponent: self.exponent.checked_add(other.exponent)?,
        })
    }
}

fn exactly(a: f64, b: f64, op: fn(Decimal, Decimal) -> Option<Decimal>) -> Option<f64> {
    op(Decimal::from_f64(a)?, Decimal::from_f64(b)?)?.to_f64()
}

pub fn add(a: f64, b: f64) -> f64 {
    exactly(a, b, Decimal::add).unwrap_or(a + b)
}

pub fn sub(a: f64, b: f64) -> f64 {
    exactly(a, -b, Decimal::add).unwrap_or(a - b)
}

pub fn mul(a: f64, b: f64) -> f64 {
    exactly(a, b, Decimal::mul).unwrap_or(a * b)
}

/// Adds a whole column at once, so it stays exact however long it is.
pub fn sum(nums: &[f64]) -> f64 {
    let exact = nums.iter().try_fold(
        Decimal {
            digits: 0,
            exponent: 0,
        },
        |total, &n| total.add(Decimal::from_f64(n)?),
    );
    exact
        .and_then(Decimal::to_f64)
        .unwrap_or_else(|| nums.iter().sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pounds_and_pence_add_exactly() {
        assert_eq!(sum(&[150227.88, 193721.17, 82269.65]), 426218.7);
        assert_eq!(add(0.1, 0.2), 0.3);
        assert_eq!(sub(0.3, 0.1), 0.2);
        assert_eq!(sub(0.1, 0.1), 0.0);
        assert_eq!(mul(19.99, 3.0), 59.97);
        assert_eq!(mul(1.1, 1.1), 1.21);
        assert_eq!(sum(&[]), 0.0);
    }

    #[test]
    fn a_long_column_of_pence_stays_exact() {
        let pennies = vec![0.01; 1_000_000];
        assert_eq!(sum(&pennies), 10_000.0);
        let mut running = 0.0;
        for _ in 0..100_000 {
            running = add(running, 0.07);
        }
        assert_eq!(running, 7_000.0);
        // Up to about ten trillion pounds, to the penny.
        assert_eq!(add(9_999_999_999_999.98, 0.01), 9_999_999_999_999.99);
    }

    #[test]
    fn answers_too_long_for_a_decimal_are_worked_out_in_binary() {
        let third = 1.0 / 3.0;
        assert_eq!(mul(third, 3.0), third * 3.0);
        assert_eq!(sum(&[third, third, third]), third + third + third);
        assert_eq!(add(1e300, 1e-300), 1e300);
        assert_eq!(mul(1e300, 1e300), f64::INFINITY);
        assert_eq!(add(f64::MAX, f64::MAX), f64::INFINITY);
    }
}
