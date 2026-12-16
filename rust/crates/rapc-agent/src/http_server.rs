use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use axum_server::tls_rustls::RustlsConfig;
use rapc_protocol::{
    APP_ID, HEADER_DEVICE_ID, HEADER_LOCAL_ADMIN, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP,
    PROTOCOL_VERSION, PairRequest, PairResponse, PairedDevicePublic, PairingQrPayload, PingResponse,
    PowerRequest, PowerResponse, StatusResponse,
};
use serde::Serialize;

use crate::netinfo::detect_network_summary;
use crate::power::{PowerController, uptime_seconds};
use crate::security::SecurityState;

#[derive(Clone)]
pub struct HttpAppState {
    pub sec: Arc<SecurityState>,
    pub power: Arc<PowerController>,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Serialize)]
struct KickResponse {
    ok: bool,
    kicked: bool,
}

pub fn build_router(state: HttpAppState) -> Router {
    Router::new()
        .route("/api/v1/ping", get(handle_ping))
        .route("/api/v1/pair", post(handle_pair))
        .route("/api/v1/status", get(handle_status))
        .route("/api/v1/power", post(handle_power))
        .route("/api/v1/session/kick", post(handle_kick))
        .route("/api/v1/devices", get(handle_list_devices))
        .route("/api/v1/devices/{device_id}", delete(handle_revoke_device))
        .route("/api/v1/local/pair/open", post(handle_local_open_pair))
        .with_state(state)
}

pub async fn run_https_server(
    state: HttpAppState,
    cert_path: &std::path::Path,
    key_path: &std::path::Path,
    https_port: u16,
    shutdown_handle: axum_server::Handle,
) -> anyhow::Result<()> {
    rapc_protocol::ensure_rustls_provider();
    let tls_cfg = RustlsConfig::from_pem_file(cert_path, key_path).await?;
    let addr: SocketAddr = format!("0.0.0.0:{https_port}").parse()?;
    let router = build_router(state);
    tracing::info!("RA-PC HTTPS control/pairing API listening on https://{addr}");
    axum_server::bind_rustls(addr, tls_cfg)
        .handle(shutdown_handle)
        .serve(router.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}

async fn handle_ping(State(st): State<HttpAppState>) -> Json<PingResponse> {
    Json(PingResponse {
        ok: true,
        app: APP_ID.to_string(),
        version: PROTOCOL_VERSION,
        quic_port: st.sec.config.quic_port,
    })
}

async fn handle_pair(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<PairRequest>,
) -> Result<Json<PairResponse>, (StatusCode, Json<ErrorBody>)> {
    let peer_ip = peer.ip();
    if st.sec.rate_limiter.lock().await.is_banned(peer_ip) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(ErrorBody {
                error: "IP temporarily locked out".into(),
            }),
        ));
    }

    if !st.sec.consume_pairing_token(&req.pairing_token).await {
        st.sec
            .record_auth_fail(peer_ip, None, "Invalid or expired pairing token")
            .await;
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(ErrorBody {
                error: "Pairing window closed or token invalid".into(),
            }),
        ));
    }

    let rec = st
        .sec
        .register_device(req.device_name, req.public_key_spki_b64, &peer.to_string())
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(ErrorBody {
                    error: e.to_string(),
                }),
            )
        })?;

    let net = detect_network_summary();
    Ok(Json(PairResponse {
        device_id: rec.device_id,
        pc_name: st.sec.config.pc_name.clone(),
        mac: net.mac_address,
        broadcast: net.broadcast_ip,
        wan_host: net.tailscale_ip,
        iroh_id: st.sec.iroh_endpoint_id.clone(),
        quic_port: st.sec.config.quic_port,
        capabilities: PowerController::capabilities(st.sec.config.dry_run),
    }))
}

async fn authenticate_http(
    st: &HttpAppState,
    peer: SocketAddr,
    headers: &HeaderMap,
    method: &Method,
    uri: &Uri,
    body: &[u8],
) -> Result<String, (StatusCode, Json<ErrorBody>)> {
    let admin_hdr = headers
        .get(HEADER_LOCAL_ADMIN)
        .and_then(|v| v.to_str().ok());
    if st.sec.verify_local_admin(admin_hdr, peer.ip()) {
        return Ok("local-admin".to_string());
    }

    let get_hdr = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(ErrorBody {
                        error: format!("Missing header {name}"),
                    }),
                )
            })
    };

    let dev_id = get_hdr(HEADER_DEVICE_ID)?;
    let ts = get_hdr(HEADER_TIMESTAMP)?;
    let nonce = get_hdr(HEADER_NONCE)?;
    let sig = get_hdr(HEADER_SIGNATURE)?;
    let path_q = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or("/");

    let dev = st
        .sec
        .verify_http_request(peer.ip(), dev_id, ts, nonce, sig, method.as_str(), path_q, body)
        .await
        .map_err(|(code, msg)| (code, Json(ErrorBody { error: msg })))?;
    Ok(dev.device_id)
}

async fn handle_status(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Json<StatusResponse>, (StatusCode, Json<ErrorBody>)> {
    let _actor = authenticate_http(&st, peer, &headers, &method, &uri, &[]).await?;
    Ok(Json(StatusResponse {
        pc_name: st.sec.config.pc_name.clone(),
        uptime_seconds: uptime_seconds(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        quic_port: st.sec.config.quic_port,
        dry_run: st.sec.config.dry_run,
        capabilities: PowerController::capabilities(st.sec.config.dry_run),
        pending_action: st.power.pending_info().await,
        active_session: st.sec.active_session_info().await,
    }))
}

async fn handle_power(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<PowerResponse>, (StatusCode, Json<ErrorBody>)> {
    let actor = authenticate_http(&st, peer, &headers, &method, &uri, &body).await?;
    let req: PowerRequest = serde_json::from_slice(&body).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody {
                error: format!("Invalid power payload: {e}"),
            }),
        )
    })?;

    st.sec.audit.log(
        "power_action",
        Some(&actor),
        Some(&peer.to_string()),
        &format!("action={} delay={}s", req.action.as_str(), req.delay_seconds),
    );

    let resp = st
        .power
        .execute(req.action, req.delay_seconds, st.sec.config.dry_run)
        .await
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorBody {
                    error: e.to_string(),
                }),
            )
        })?;
    Ok(Json(resp))
}

async fn handle_kick(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Json<KickResponse>, (StatusCode, Json<ErrorBody>)> {
    let actor = authenticate_http(&st, peer, &headers, &method, &uri, &[]).await?;
    let kicked = st
        .sec
        .kick_active_session("Kicked via API / CLI", &actor)
        .await;
    Ok(Json(KickResponse { ok: true, kicked }))
}

async fn handle_list_devices(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Json<Vec<PairedDevicePublic>>, (StatusCode, Json<ErrorBody>)> {
    let _actor = authenticate_http(&st, peer, &headers, &method, &uri, &[]).await?;
    Ok(Json(st.sec.list_devices().await))
}

async fn handle_revoke_device(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(device_id): Path<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let actor = authenticate_http(&st, peer, &headers, &method, &uri, &[]).await?;
    let removed = st.sec.revoke_device(&device_id, &actor).await.map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorBody {
                error: e.to_string(),
            }),
        )
    })?;
    if removed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((
            StatusCode::NOT_FOUND,
            Json(ErrorBody {
                error: "Device not found".into(),
            }),
        ))
    }
}

async fn handle_local_open_pair(
    State(st): State<HttpAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<PairingQrPayload>, (StatusCode, Json<ErrorBody>)> {
    let admin_hdr = headers
        .get(HEADER_LOCAL_ADMIN)
        .and_then(|v| v.to_str().ok());
    if !st.sec.verify_local_admin(admin_hdr, peer.ip()) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ErrorBody {
                error: "Local loopback admin token required".into(),
            }),
        ));
    }
    let token = st.sec.open_pairing_window().await;
    let net = detect_network_summary();
    Ok(Json(PairingQrPayload {
        v: PROTOCOL_VERSION,
        app: APP_ID.to_string(),
        name: st.sec.config.pc_name.clone(),
        host: net.lan_ip,
        wan: net.tailscale_ip,
        iroh: st.sec.iroh_endpoint_id.clone(),
        port: st.sec.config.https_port,
        qport: st.sec.config.quic_port,
        mac: net.mac_address,
        bcast: net.broadcast_ip,
        fp: st.sec.cert_fingerprint_hex.clone(),
        tok: token,
    }))
}
