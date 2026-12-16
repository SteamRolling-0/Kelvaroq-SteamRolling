// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[macro_export]
macro_rules! location {
    ($name:literal $(,)?) => {
        $crate::__for_build! {
            tracy: { $crate::__support::tracy_client::span_location!($name) }
            plain: { &$crate::Location }
        }
    };
}

#[macro_export]
macro_rules! zone {
    ($name:literal $(,)?) => {
        $crate::__for_build! {
            tracy: {
                if $crate::connected() {
                    $crate::Zone::at($crate::location!($name))
                } else {
                    $crate::Zone::off()
                }
            }
            plain: { $crate::Zone::off() }
        }
    };
    ($name:literal, $($words:tt)+) => {
        $crate::__for_build! {
            tracy: {
                $crate::__support::with_words(
                    $crate::zone!($name),
                    ::core::format_args!($($words)+),
                )
            }
            plain: {
                if false {
                    $crate::__support::ignore_text(::core::format_args!($($words)+));
                }
                $crate::Zone::off()
            }
        }
    };
}

#[macro_export]
macro_rules! zone_fine {
    ($($zone:tt)+) => {
        $crate::__for_build! {
            tracy: {
                if $crate::fine() {
                    $crate::zone!($($zone)+)
                } else {
                    $crate::Zone::off()
                }
            }
            plain: { $crate::zone!($($zone)+) }
        }
    };
}

#[macro_export]
macro_rules! frame_mark_named {
    ($name:literal $(,)?) => {
        $crate::__for_build! {
            tracy: {
                $crate::__support::mark_frame($crate::__support::tracy_client::frame_name!($name))
            }
            plain: {}
        }
    };
}

#[macro_export]
macro_rules! plot {
    ($name:literal, $value:expr $(,)?) => {
        $crate::__for_build! {
            tracy: {
                if $crate::connected() {
                    $crate::__support::tracy_client::plot!($name, $value as f64);
                }
            }
            plain: {
                if false {
                    $crate::__support::ignore_value($value as f64);
                }
            }
        }
    };
}

#[macro_export]
macro_rules! message {
    ($($words:tt)+) => {
        $crate::__for_build! {
            tracy: {
                if $crate::connected() {
                    $crate::__support::send_message(::core::format_args!($($words)+));
                }
            }
            plain: {
                if false {
                    $crate::__support::ignore_text(::core::format_args!($($words)+));
                }
            }
        }
    };
}
