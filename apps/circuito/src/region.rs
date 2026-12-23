// SPDX-License-Identifier: MIT OR Apache-2.0
//! Numbers as the person's region writes them: `1,59 kHz` where the decimal mark is a comma.
//!
//! What Circuito shows (measurements, results, plot axes) follows the system's region. Documents,
//! part values and scripts keep the SPICE spelling with a point, `4.7k`, so a file reads the same
//! everywhere; a value typed with a comma is written that way.

use std::sync::atomic::{AtomicU32, Ordering};

/// A point until [`follow_system`]: engines, tests and files do not depend on the computer.
static DECIMAL: AtomicU32 = AtomicU32::new('.' as u32);

/// Takes the decimal mark from the system's region and returns it, for the number fields.
pub fn follow_system() -> char {
    let mark = nodalia_region::system().decimal;
    DECIMAL.store(u32::from(mark), Ordering::Relaxed);
    mark
}

/// A number written with a point, shown with the region's decimal mark.
pub fn shown(number: &str) -> String {
    let mark = char::from_u32(DECIMAL.load(Ordering::Relaxed)).unwrap_or('.');
    with_mark(number, mark)
}

fn with_mark(number: &str, mark: char) -> String {
    number.replacen('.', mark.encode_utf8(&mut [0; 4]), 1)
}

/// Two shown numbers side by side: `1.50, 2.00`, or `1,50; 2,00` where a comma marks the decimals.
pub fn pair(x: &str, y: &str) -> String {
    let between = if x.contains(',') || y.contains(',') {
        "; "
    } else {
        ", "
    };
    format!("{x}{between}{y}")
}

/// A part value as documents write it: `4,7k` becomes `4.7k`. Text that is not one number with one
/// comma (a waveform, a part's name) stays as typed.
pub fn typed_value(text: &str) -> String {
    let point = text.trim().replacen(',', ".", 1);
    let one_number = !text.contains('.') && circuito_core::parse_value(&point).is_ok();
    if text.contains(',') && one_number {
        point
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_show_the_decimal_mark_of_the_region() {
        assert_eq!(with_mark("1.59 kHz", ','), "1,59 kHz");
        assert_eq!(with_mark("-6.88", ','), "-6,88");
        assert_eq!(with_mark("100", ','), "100");
        assert_eq!(with_mark("1.59", '.'), "1.59");
        assert_eq!(shown("1.5"), "1.5", "a point until the app asks the system");
    }

    #[test]
    fn two_numbers_stay_apart_from_their_decimals() {
        assert_eq!(pair("1.50", "2.00"), "1.50, 2.00");
        assert_eq!(pair("1,50", "2,00"), "1,50; 2,00");
    }

    #[test]
    fn a_value_typed_with_a_comma_is_stored_with_a_point() {
        assert_eq!(typed_value("4,7k"), "4.7k");
        assert_eq!(typed_value(" 0,1u "), "0.1u");
        assert_eq!(typed_value("4.7k"), "4.7k");
        for kept in ["1N4148", "SIN(0, 1, 1k)", "1,2,3", "1.000,5", "a,b", ""] {
            assert_eq!(typed_value(kept), kept);
        }
    }
}
