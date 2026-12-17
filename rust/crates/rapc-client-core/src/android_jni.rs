use std::collections::HashMap;
use std::panic::catch_unwind;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicI64, Ordering},
};

use jni::JNIEnv;
use jni::JavaVM;
use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jfloat, jint, jlong, jstring};
use rapc_protocol::{ControlMessage, MouseButton, PairRequest, RpcCommand};

use crate::client::{
    ConnectParams, RapcSessionHandle, SessionCallbacks, execute_iroh_pair_blocking,
    execute_iroh_rpc_blocking,
};

static HANDLES: OnceLock<Mutex<HashMap<i64, Arc<RapcSessionHandle>>>> = OnceLock::new();
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn handles() -> &'static Mutex<HashMap<i64, Arc<RapcSessionHandle>>> {
    HANDLES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_handle(id: jlong) -> Option<Arc<RapcSessionHandle>> {
    handles().lock().ok()?.get(&id).cloned()
}

struct JniCallbacks {
    vm: JavaVM,
    obj: GlobalRef,
}

impl SessionCallbacks for JniCallbacks {
    fn sign_challenge(&self, canonical_payload: &[u8]) -> Option<String> {
        let mut env = self.vm.attach_current_thread().ok()?;
        let arr: JByteArray = env.byte_array_from_slice(canonical_payload).ok()?;
        let res = env
            .call_method(
                self.obj.as_obj(),
                "signChallenge",
                "([B)Ljava/lang/String;",
                &[JValue::Object(&arr)],
            )
            .ok()?;
        let obj = res.l().ok()?;
        if obj.is_null() {
            return None;
        }
        let jstr = JString::from(obj);
        env.get_string(&jstr).ok().map(|s| s.into())
    }

    fn on_connected(
        &self,
        route: &str,
        session_id: &str,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        encoder_name: &str,
        displays_json: &str,
        active_display: u32,
    ) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(j_route) = env.new_string(route) else {
            return;
        };
        let Ok(j_sid) = env.new_string(session_id) else {
            return;
        };
        let Ok(j_enc) = env.new_string(encoder_name) else {
            return;
        };
        let Ok(j_disp) = env.new_string(displays_json) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onConnected",
            "(Ljava/lang/String;Ljava/lang/String;IIIILjava/lang/String;Ljava/lang/String;I)V",
            &[
                JValue::Object(&j_route),
                JValue::Object(&j_sid),
                JValue::Int(width as jint),
                JValue::Int(height as jint),
                JValue::Int(fps as jint),
                JValue::Int(bitrate_kbps as jint),
                JValue::Object(&j_enc),
                JValue::Object(&j_disp),
                JValue::Int(active_display as jint),
            ],
        );
    }

    fn on_video_frame(
        &self,
        frame_id: u64,
        pts_us: u64,
        width: u16,
        height: u16,
        is_keyframe: bool,
        nal_bytes: &[u8],
    ) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(arr) = env.byte_array_from_slice(nal_bytes) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onVideoFrame",
            "(JJIIZ[B)V",
            &[
                JValue::Long(frame_id as jlong),
                JValue::Long(pts_us as jlong),
                JValue::Int(width as jint),
                JValue::Int(height as jint),
                JValue::Bool(if is_keyframe { 1 } else { 0 }),
                JValue::Object(&arr),
            ],
        );
    }

    fn on_stream_config(
        &self,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        active_display: u32,
        encoder_name: &str,
    ) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(j_enc) = env.new_string(encoder_name) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onStreamConfig",
            "(IIIIILjava/lang/String;)V",
            &[
                JValue::Int(width as jint),
                JValue::Int(height as jint),
                JValue::Int(fps as jint),
                JValue::Int(bitrate_kbps as jint),
                JValue::Int(active_display as jint),
                JValue::Object(&j_enc),
            ],
        );
    }

    fn on_clipboard(&self, text: &str) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(j_txt) = env.new_string(text) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onClipboard",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&j_txt)],
        );
    }

    fn on_stats(&self, route: &str, rtt_ms: u32, fps: u32, kbps: u32) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(j_route) = env.new_string(route) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onStats",
            "(Ljava/lang/String;III)V",
            &[
                JValue::Object(&j_route),
                JValue::Int(rtt_ms as jint),
                JValue::Int(fps as jint),
                JValue::Int(kbps as jint),
            ],
        );
    }

    fn on_disconnected(&self, reason: &str) {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(j_reason) = env.new_string(reason) else {
            return;
        };
        let _ = env.call_method(
            self.obj.as_obj(),
            "onDisconnected",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&j_reason)],
        );
    }
}

fn jstr_opt(env: &mut JNIEnv, s: JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    let val: String = env.get_string(&s).ok()?.into();
    if val.trim().is_empty() {
        None
    } else {
        Some(val)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeInitLogging(
    _env: JNIEnv,
    _class: JClass,
) {
    let _ = catch_unwind(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("RA-PC-Rust"),
        );
    });
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeConnect(
    mut env: JNIEnv,
    _class: JClass,
    lan_host: JString,
    wan_host: JString,
    iroh_id: JString,
    quic_port: jint,
    cert_fp_hex: JString,
    device_id: JString,
    max_width: jint,
    max_height: jint,
    target_fps: jint,
    bitrate_kbps: jint,
    view_only: jboolean,
    callback_obj: JObject,
) -> jlong {
    let lan = jstr_opt(&mut env, lan_host);
    let wan = jstr_opt(&mut env, wan_host);
    let iroh = jstr_opt(&mut env, iroh_id);
    let Some(fp) = jstr_opt(&mut env, cert_fp_hex) else {
        return 0;
    };
    let Some(dev_id) = jstr_opt(&mut env, device_id) else {
        return 0;
    };
    let Ok(vm) = env.get_java_vm() else {
        return 0;
    };
    let Ok(global_cb) = env.new_global_ref(callback_obj) else {
        return 0;
    };

    let params = ConnectParams {
        lan_host: lan,
        wan_host: wan,
        iroh_id: iroh,
        quic_port: quic_port.clamp(1, 65535) as u16,
        cert_fingerprint_hex: fp,
        device_id: dev_id,
        max_width: max_width.clamp(320, 3840) as u16,
        max_height: max_height.clamp(240, 2160) as u16,
        target_fps: target_fps.clamp(5, 120) as u8,
        bitrate_kbps: bitrate_kbps.clamp(300, 50_000) as u32,
        view_only: view_only != 0,
    };

    let cb = Arc::new(JniCallbacks {
        vm,
        obj: global_cb,
    });
    let session = RapcSessionHandle::connect(params, cb);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = handles().lock() {
        map.insert(id, session);
    }
    id
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeIrohRpc(
    mut env: JNIEnv,
    _class: JClass,
    iroh_id: JString,
    cert_fp_hex: JString,
    device_id: JString,
    rpc_json: JString,
    signer_obj: JObject,
) -> jstring {
    let make_jstr = |env: &mut JNIEnv, s: &str| -> jstring {
        env.new_string(s)
            .map(|js| js.into_raw())
            .unwrap_or(std::ptr::null_mut())
    };

    let Some(iroh) = jstr_opt(&mut env, iroh_id) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing Iroh P2P ID"}"#);
    };
    let Some(fp) = jstr_opt(&mut env, cert_fp_hex) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing cert fingerprint"}"#);
    };
    let Some(dev_id) = jstr_opt(&mut env, device_id) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing device_id"}"#);
    };
    let Some(raw_rpc) = jstr_opt(&mut env, rpc_json) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing RPC command JSON"}"#);
    };
    let rpc_cmd: RpcCommand = match serde_json::from_str(&raw_rpc) {
        Ok(c) => c,
        Err(e) => {
            let msg = serde_json::json!({ "ok": false, "error": format!("Invalid RPC JSON: {e}") });
            return make_jstr(&mut env, &msg.to_string());
        }
    };
    let Ok(vm) = env.get_java_vm() else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"JavaVM unavailable"}"#);
    };
    let Ok(global_signer) = env.new_global_ref(signer_obj) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"GlobalRef failed"}"#);
    };

    let res = execute_iroh_rpc_blocking(&iroh, &fp, &dev_id, rpc_cmd, move |canonical| {
        let mut s_env = vm.attach_current_thread().ok()?;
        let arr: JByteArray = s_env.byte_array_from_slice(canonical).ok()?;
        let out = s_env
            .call_method(
                global_signer.as_obj(),
                "signChallenge",
                "([B)Ljava/lang/String;",
                &[JValue::Object(&arr)],
            )
            .ok()?
            .l()
            .ok()?;
        if out.is_null() {
            return None;
        }
        let js = JString::from(out);
        s_env.get_string(&js).ok().map(|s| s.into())
    });

    let envelope = match res {
        Ok((route, ControlMessage::RpcStatusResponse { status })) => {
            serde_json::json!({ "ok": true, "route": route, "status": status })
        }
        Ok((route, ControlMessage::RpcPowerResponse { power })) => {
            serde_json::json!({ "ok": true, "route": route, "power": power })
        }
        Ok((route, ControlMessage::RpcKickResponse { kicked })) => {
            serde_json::json!({ "ok": true, "route": route, "kicked": kicked })
        }
        Ok((route, other)) => {
            serde_json::json!({ "ok": false, "route": route, "error": format!("Unexpected RPC reply: {other:?}") })
        }
        Err(e) => {
            serde_json::json!({ "ok": false, "error": format!("{e:#}") })
        }
    };

    make_jstr(&mut env, &envelope.to_string())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeIrohPair(
    mut env: JNIEnv,
    _class: JClass,
    iroh_id: JString,
    pairing_token: JString,
    device_name: JString,
    public_key_spki_b64: JString,
) -> jstring {
    let make_jstr = |env: &mut JNIEnv, s: &str| -> jstring {
        env.new_string(s)
            .map(|js| js.into_raw())
            .unwrap_or(std::ptr::null_mut())
    };

    let Some(iroh) = jstr_opt(&mut env, iroh_id) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing Iroh P2P ID"}"#);
    };
    let Some(tok) = jstr_opt(&mut env, pairing_token) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing pairing token"}"#);
    };
    let dev_name = jstr_opt(&mut env, device_name).unwrap_or_else(|| "Android Device".into());
    let Some(spki) = jstr_opt(&mut env, public_key_spki_b64) else {
        return make_jstr(&mut env, r#"{"ok":false,"error":"Missing public key SPKI"}"#);
    };

    let req = PairRequest {
        pairing_token: tok,
        device_name: dev_name,
        public_key_spki_b64: spki,
    };

    let envelope = match execute_iroh_pair_blocking(&iroh, req) {
        Ok((route, pair)) => serde_json::json!({ "ok": true, "route": route, "pair": pair }),
        Err(e) => serde_json::json!({ "ok": false, "error": format!("{e:#}") }),
    };

    make_jstr(&mut env, &envelope.to_string())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendMouseMove(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    relative: jboolean,
    x: jfloat,
    y: jfloat,
) {
    if let Some(h) = get_handle(handle) {
        h.send_mouse_move(relative != 0, x, y);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendMouseButton(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    button_code: jint,
    down: jboolean,
) {
    let btn = match button_code {
        0 => MouseButton::Left,
        1 => MouseButton::Right,
        2 => MouseButton::Middle,
        3 => MouseButton::X1,
        4 => MouseButton::X2,
        _ => return,
    };
    if let Some(h) = get_handle(handle) {
        h.send_mouse_button(btn, down != 0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendMouseWheel(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    dx: jint,
    dy: jint,
) {
    if let Some(h) = get_handle(handle) {
        h.send_mouse_wheel(dx, dy);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendKey(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    vk: jint,
    down: jboolean,
) {
    if let Some(h) = get_handle(handle) {
        h.send_key(vk.clamp(0, 65535) as u16, down != 0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendUnicode(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    text: JString,
) {
    if let (Some(h), Some(t)) = (get_handle(handle), jstr_opt(&mut env, text)) {
        h.send_unicode(t);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendSas(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if let Some(h) = get_handle(handle) {
        h.send_sas();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeRequestKeyframe(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if let Some(h) = get_handle(handle) {
        h.request_keyframe();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSetQuality(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    max_width: jint,
    max_height: jint,
    target_fps: jint,
    bitrate_kbps: jint,
) {
    if let Some(h) = get_handle(handle) {
        h.set_quality(
            max_width.clamp(320, 3840) as u16,
            max_height.clamp(240, 2160) as u16,
            target_fps.clamp(5, 120) as u8,
            bitrate_kbps.clamp(300, 50_000) as u32,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSelectDisplay(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    display_index: jint,
) {
    if let Some(h) = get_handle(handle) {
        h.select_display(display_index.max(0) as u32);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSetViewOnly(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
    view_only: jboolean,
) {
    if let Some(h) = get_handle(handle) {
        h.set_view_only(view_only != 0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeSendClipboard(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    text: JString,
) {
    if let (Some(h), Some(t)) = (get_handle(handle), jstr_opt(&mut env, text)) {
        h.send_clipboard(t);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativePullClipboard(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if let Some(h) = get_handle(handle) {
        h.pull_clipboard();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_rapc_app_nativecore_RapcNativeClient_nativeDisconnect(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if let Ok(mut map) = handles().lock() {
        if let Some(h) = map.remove(&handle) {
            h.disconnect();
        }
    }
}
