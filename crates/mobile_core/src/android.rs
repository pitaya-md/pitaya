//! Certificates are checked by Android itself, which Rust can only ask through the Java machine.

#![allow(unsafe_code)]

use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_mangle,
    objects::{JClass, JObject},
};

/// Kotlin calls it once with the context of the app, before the first request.
#[jni_mangle("app.pitaya.core.Certificates")]
pub fn prepare<'caller>(
    mut machine: EnvUnowned<'caller>,
    _: JClass<'caller>,
    context: JObject<'caller>,
) {
    machine
        .with_env(|machine| rustls_platform_verifier::android::init_with_env(machine, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}
