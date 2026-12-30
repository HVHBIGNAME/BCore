//! JNI wrapper for the read-only BCore status/health FFI boundary.
//!
//! Java class: `dev.bcore.app.NativeStatus`.
//! Only integer handles and JSON strings cross JNI; no world or gameplay
//! mutation is exposed.

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use std::ptr;

fn to_jstring(env: &mut JNIEnv<'_>, value: Option<String>) -> jstring {
    let Some(value) = value else {
        return ptr::null_mut();
    };
    match env.new_string(value) {
        Ok(output) => output.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_abiVersion<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jint {
    bcore_ffi::bcore_ffi_abi_version() as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_createServer<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jlong {
    bcore_ffi::bcore_ffi_server_create() as jlong
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_createServerWithViewDistance<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    view_distance: jint,
) -> jlong {
    bcore_ffi::bcore_ffi_server_create_with_view_distance(view_distance) as jlong
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_destroyServer<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jboolean {
    if handle < 0 {
        return 0;
    }
    bcore_ffi::bcore_ffi_server_destroy(handle as u64) as jboolean
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_defaultHealthJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    to_jstring(&mut env, Some(bcore_ffi::default_health_json()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_defaultMetricsJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    to_jstring(&mut env, Some(bcore_ffi::default_metrics_json()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_defaultPlayersJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    to_jstring(&mut env, Some(bcore_ffi::default_players_json()))
}

fn server_json(handle: jlong, path: &str) -> Option<String> {
    let handle = u64::try_from(handle).ok()?;
    bcore_ffi::server_response_json(handle, path)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_healthJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jstring {
    to_jstring(&mut env, server_json(handle, "/health"))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_metricsJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jstring {
    to_jstring(&mut env, server_json(handle, "/metrics"))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_playersJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jstring {
    to_jstring(&mut env, server_json(handle, "/players"))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_serverProtocol<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jint {
    let Ok(handle) = u64::try_from(handle) else {
        return -1;
    };
    bcore_ffi::bcore_ffi_server_protocol(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_serverDataVersion<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jint {
    let Ok(handle) = u64::try_from(handle) else {
        return -1;
    };
    bcore_ffi::bcore_ffi_server_data_version(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_bcore_app_NativeStatus_responseJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    path: JString<'local>,
) -> jstring {
    let path: String = match env.get_string(&path) {
        Ok(value) => value.into(),
        Err(_) => return ptr::null_mut(),
    };
    to_jstring(&mut env, server_json(handle, &path))
}

#[cfg(test)]
mod tests {
    #[test]
    fn jni_crate_links_ffi_defaults() {
        assert_eq!(bcore_ffi::bcore_ffi_abi_version(), 1);
        assert!(bcore_ffi::default_health_json().contains("minecraft\":\"26.3"));
    }
}
