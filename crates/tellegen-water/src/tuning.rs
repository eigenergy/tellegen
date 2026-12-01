//! POUNCE option overrides for benchmarking and tuning.
//!
//! The NC and NCD solves set POUNCE's tolerances from [`WaterNlpOptions`]
//! and leave every other option at POUNCE's default. To compare settings
//! (barrier strategy, warm starts, linear solver ordering, complementarity
//! strategy), [`with_pounce_options`] runs a closure with extra options set
//! on every POUNCE application it creates on this thread. Each value is
//! tried as an integer, then a number, then a string, as POUNCE's option
//! registry types it. This is a measurement hook, not configuration: the
//! settings that earn their place become defaults in the solves.
//!
//! [`WaterNlpOptions`]: crate::WaterNlpOptions

use std::cell::RefCell;

thread_local! {
    static OVERRIDES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Run `f` with `options` (`(name, value)`) set on every POUNCE application
/// created on this thread meanwhile.
pub fn with_pounce_options<R>(options: &[(String, String)], f: impl FnOnce() -> R) -> R {
    let before = OVERRIDES.with(|o| std::mem::replace(&mut *o.borrow_mut(), options.to_vec()));
    let out = f();
    OVERRIDES.with(|o| *o.borrow_mut() = before);
    out
}

/// Whether the overrides on this thread set `name`.
pub(crate) fn overrides(name: &str) -> bool {
    OVERRIDES.with(|o| o.borrow().iter().any(|(n, _)| n == name))
}

/// Set the overrides on `list`; an option POUNCE refuses names itself.
pub(crate) fn apply(
    list: &mut pounce_rs::pounce_common::options_list::OptionsList,
) -> Result<(), String> {
    OVERRIDES.with(|o| {
        for (name, value) in o.borrow().iter() {
            let ok = if let Ok(i) = value.parse::<i32>() {
                list.set_integer_value(name, i, true, false).is_ok()
                    || list
                        .set_numeric_value(name, f64::from(i), true, false)
                        .is_ok()
            } else if let Ok(x) = value.parse::<f64>() {
                list.set_numeric_value(name, x, true, false).is_ok()
            } else {
                list.set_string_value(name, value, true, false).is_ok()
            };
            if !ok {
                return Err(format!("POUNCE refused option {name} = {value}"));
            }
        }
        Ok(())
    })
}
