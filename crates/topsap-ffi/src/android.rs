//! Android JNI 包装：将 Kotlin `NativeBridge` 调用转发到核心句柄。

use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;

use jni::objects::{JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jbyteArray, jint, jlong, jstring};
use jni::JNIEnv;
use topsap_core::tls;

use crate::CoreHandle;

fn get_string(env: &mut JNIEnv, value: &JString) -> Option<String> {
    env.get_string(value).ok().map(Into::into)
}

fn new_string(env: &mut JNIEnv, value: &str) -> jstring {
    env.new_string(value)
        .map(|text| text.into_raw())
        .unwrap_or(ptr::null_mut())
}

fn handle_ref<'a>(handle: jlong) -> Option<&'a CoreHandle> {
    if handle == 0 {
        return None;
    }
    Some(unsafe { &*(handle as usize as *const CoreHandle) })
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeCreate(
    mut env: JNIEnv,
    _class: JClass,
    data_dir: JString,
) -> jlong {
    let Some(dir) = get_string(&mut env, &data_dir) else {
        return 0;
    };
    let Ok(handle) = CoreHandle::new(PathBuf::from(dir)) else {
        return 0;
    };
    if let Ok(vm) = env.get_java_vm() {
        let vm = Arc::new(vm);
        tls::set_socket_protector(Arc::new(move |fd| {
            let Ok(mut guard) = vm.attach_current_thread() else {
                return false;
            };
            let result = guard.call_static_method(
                "dev/topsap/mobile/TopSapVpnService",
                "protectSocket",
                "(I)Z",
                &[JValue::Int(fd)],
            );
            matches!(result, Ok(JValue::Bool(1)))
        }));
    }
    Box::into_raw(Box::new(handle)) as jlong
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeDestroy(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            drop(Box::from_raw(handle as usize as *mut CoreHandle));
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeCall(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    command: JString,
    args: JString,
) -> jstring {
    let Some(core) = handle_ref(handle) else {
        return new_string(&mut env, r#"{"ok":false,"error":"核心句柄为空"}"#);
    };
    let Some(command) = get_string(&mut env, &command) else {
        return new_string(&mut env, r#"{"ok":false,"error":"命令为空"}"#);
    };
    let args = get_string(&mut env, &args).unwrap_or_else(|| "{}".to_string());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        core.runtime.block_on(core.dispatch(&command, &args))
    }))
    .unwrap_or_else(|_| Err("核心处理命令时发生内部错误".to_string()));
    let envelope = match result {
        Ok(data) => serde_json::json!({"ok": true, "data": data}),
        Err(error) => serde_json::json!({"ok": false, "error": error}),
    };
    new_string(&mut env, &envelope.to_string())
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativePollEvent(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    timeout_ms: jint,
) -> jstring {
    let Some(core) = handle_ref(handle) else {
        return ptr::null_mut();
    };
    match core.events.poll(timeout_ms.max(0) as u32) {
        Some(event) => new_string(&mut env, &event),
        None => ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeAttachVpn(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) -> jint {
    let Some(core) = handle_ref(handle) else {
        return 0;
    };
    if core.vpn.attach_channel().is_ok() {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeAttachVpnFailed(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    error: JString,
) {
    let Some(core) = handle_ref(handle) else {
        return;
    };
    let message = get_string(&mut env, &error).unwrap_or_else(|| "建立系统 VPN 失败".to_string());
    core.vpn.attach_failed(message);
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeVpnUplink(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    data: JByteArray,
) -> jint {
    let Some(core) = handle_ref(handle) else {
        return 0;
    };
    let Ok(bytes) = env.convert_byte_array(&data) else {
        return 0;
    };
    if core.vpn.push_uplink(bytes) {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_topsap_mobile_NativeBridge_nativeVpnDownlinkWait(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    timeout_ms: jint,
) -> jbyteArray {
    let Some(core) = handle_ref(handle) else {
        return ptr::null_mut();
    };
    match core.vpn.wait_downlink(timeout_ms.max(0) as u32) {
        Some(packet) => env
            .byte_array_from_slice(&packet)
            .map(|array| array.into_raw())
            .unwrap_or(ptr::null_mut()),
        None => ptr::null_mut(),
    }
}

#[allow(dead_code)]
fn _assert_object_send(_: JObject) {}
