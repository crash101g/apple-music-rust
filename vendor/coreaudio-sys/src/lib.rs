// A local copy of a published library: its warnings are not ours to fix.
#![allow(warnings)]
#![cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos"))]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

include!(concat!(env!("OUT_DIR"), "/coreaudio.rs"));
