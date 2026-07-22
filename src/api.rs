use std::ffi::c_void;
use std::ptr;

use serde::Deserialize;
use serde_json::Value;

const HOST: &str = "discord.com";
const API_V10: &str = "/api/v10";
const API_V9: &str = "/api/v9";

type HInternet = *mut c_void;

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
const HTTPS_PORT: u16 = 443;

#[link(name = "winhttp")]
unsafe extern "system" {
    fn WinHttpOpen(
        user_agent: *const u16,
        access_type: u32,
        proxy_name: *const u16,
        proxy_bypass: *const u16,
        flags: u32,
    ) -> HInternet;
    fn WinHttpConnect(
        session: HInternet,
        server_name: *const u16,
        server_port: u16,
        reserved: u32,
    ) -> HInternet;
    fn WinHttpOpenRequest(
        connect: HInternet,
        verb: *const u16,
        object_name: *const u16,
        version: *const u16,
        referrer: *const u16,
        accept_types: *const *const u16,
        flags: u32,
    ) -> HInternet;
    fn WinHttpAddRequestHeaders(
        request: HInternet,
        headers: *const u16,
        headers_length: u32,
        modifiers: u32,
    ) -> i32;
    fn WinHttpSetTimeouts(
        internet: HInternet,
        resolve_timeout: i32,
        connect_timeout: i32,
        send_timeout: i32,
        receive_timeout: i32,
    ) -> i32;
    fn WinHttpSendRequest(
        request: HInternet,
        headers: *const u16,
        headers_length: u32,
        optional: *mut c_void,
        optional_length: u32,
        total_length: u32,
        context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(request: HInternet, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        request: HInternet,
        info_level: u32,
        name: *const u16,
        buffer: *mut c_void,
        buffer_length: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpQueryDataAvailable(request: HInternet, available: *mut u32) -> i32;
    fn WinHttpReadData(
        request: HInternet,
        buffer: *mut c_void,
        bytes_to_read: u32,
        bytes_read: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(internet: HInternet) -> i32;
}

struct InternetHandle(HInternet);

impl Drop for InternetHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: The handle was returned by WinHTTP and is owned by this wrapper.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

#[derive(Clone, Debug)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub owner_id: String,
    pub flags: u64,
}

impl Application {
    pub fn social_sdk_enabled(&self) -> bool {
        self.flags & (1 << 10) != 0
    }
}

#[derive(Debug, Deserialize)]
struct ApplicationPayload {
    id: String,
    name: String,
    #[serde(default)]
    flags: u64,
    owner: Option<OwnerPayload>,
    team: Option<TeamPayload>,
}

#[derive(Debug, Deserialize)]
struct OwnerPayload {
    id: String,
}

#[derive(Debug, Deserialize)]
struct TeamPayload {
    owner_user_id: String,
}

#[derive(Clone, Debug)]
pub struct ApiError {
    pub status: Option<u16>,
    pub code: Option<i64>,
    pub message: String,
}

impl ApiError {
    pub fn is_missing_oauth(&self) -> bool {
        self.code == Some(50025) || self.message.contains("Invalid OAuth2 access token")
    }

    pub fn user_message(&self) -> String {
        match self.status {
            Some(status) => format!("Discord respondió con HTTP {status}: {}", self.message),
            None => self.message.clone(),
        }
    }
}

struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn windows_error(action: &str) -> ApiError {
    ApiError {
        status: None,
        code: None,
        message: format!("{action}: {}", std::io::Error::last_os_error()),
    }
}

fn normalized_token(token: &str) -> Result<String, ApiError> {
    let trimmed = token.trim();
    if trimmed.contains(['\r', '\n']) {
        return Err(ApiError {
            status: None,
            code: None,
            message: "El token contiene caracteres no permitidos.".to_owned(),
        });
    }
    if trimmed.to_ascii_lowercase().starts_with("bot ") {
        Ok(trimmed.to_owned())
    } else {
        Ok(format!("Bot {trimmed}"))
    }
}

fn request(
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<HttpResponse, ApiError> {
    let user_agent = wide("Phifi-Widget-Studio/1.0 (+https://github.com/qvsphifi)");
    let host = wide(HOST);
    let method = wide(method);
    let path = wide(path);
    let auth = normalized_token(token)?;
    let headers = wide(&format!(
        "Authorization: {auth}\r\nContent-Type: application/json\r\nAccept: application/json\r\n"
    ));
    let mut payload = body
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|error| ApiError {
            status: None,
            code: None,
            message: format!("No se pudo preparar el JSON: {error}"),
        })?
        .unwrap_or_default();

    // SAFETY: All pointers remain valid for the duration of each WinHTTP call. Every returned
    // handle is wrapped immediately and released exactly once by InternetHandle::drop.
    unsafe {
        let session = InternetHandle(WinHttpOpen(
            user_agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(windows_error("No se pudo iniciar WinHTTP"));
        }
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 20_000, 25_000);

        let connection = InternetHandle(WinHttpConnect(session.0, host.as_ptr(), HTTPS_PORT, 0));
        if connection.0.is_null() {
            return Err(windows_error("No se pudo conectar con discord.com"));
        }

        let request = InternetHandle(WinHttpOpenRequest(
            connection.0,
            method.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(windows_error("No se pudo crear la solicitud HTTPS"));
        }

        if WinHttpAddRequestHeaders(
            request.0,
            headers.as_ptr(),
            u32::MAX,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        ) == 0
        {
            return Err(windows_error(
                "No se pudieron establecer los encabezados HTTPS",
            ));
        }

        let payload_ptr = if payload.is_empty() {
            ptr::null_mut()
        } else {
            payload.as_mut_ptr().cast::<c_void>()
        };
        let payload_len = u32::try_from(payload.len()).map_err(|_| ApiError {
            status: None,
            code: None,
            message: "La muestra JSON es demasiado grande.".to_owned(),
        })?;
        if WinHttpSendRequest(
            request.0,
            ptr::null(),
            0,
            payload_ptr,
            payload_len,
            payload_len,
            0,
        ) == 0
        {
            return Err(windows_error("No se pudo enviar la solicitud a Discord"));
        }
        if WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0 {
            return Err(windows_error("No se pudo recibir la respuesta de Discord"));
        }

        let mut status = 0_u32;
        let mut status_size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status as *mut u32).cast::<c_void>(),
            &mut status_size,
            ptr::null_mut(),
        ) == 0
        {
            return Err(windows_error("No se pudo leer el estado HTTP"));
        }

        let mut response_body = Vec::new();
        loop {
            let mut available = 0_u32;
            if WinHttpQueryDataAvailable(request.0, &mut available) == 0 {
                return Err(windows_error("No se pudo leer la respuesta de Discord"));
            }
            if available == 0 {
                break;
            }
            let start = response_body.len();
            response_body.resize(start + available as usize, 0);
            let mut read = 0_u32;
            if WinHttpReadData(
                request.0,
                response_body[start..].as_mut_ptr().cast::<c_void>(),
                available,
                &mut read,
            ) == 0
            {
                return Err(windows_error(
                    "No se pudo descargar la respuesta de Discord",
                ));
            }
            response_body.truncate(start + read as usize);
        }

        Ok(HttpResponse {
            status: status as u16,
            body: response_body,
        })
    }
}

fn decode_error(response: HttpResponse) -> ApiError {
    let text = String::from_utf8_lossy(&response.body).into_owned();
    if let Ok(value) = serde_json::from_slice::<Value>(&response.body) {
        ApiError {
            status: Some(response.status),
            code: value.get("code").and_then(Value::as_i64),
            message: value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(&text)
                .to_owned(),
        }
    } else {
        ApiError {
            status: Some(response.status),
            code: None,
            message: if text.is_empty() {
                "Respuesta sin contenido".to_owned()
            } else {
                text.chars().take(500).collect()
            },
        }
    }
}

fn send_json(
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<Value, ApiError> {
    let response = request(method, path, token, body)?;
    if !(200..300).contains(&response.status) {
        return Err(decode_error(response));
    }
    serde_json::from_slice(&response.body).map_err(|error| ApiError {
        status: Some(response.status),
        code: None,
        message: format!("Discord devolvió una respuesta inesperada: {error}"),
    })
}

fn send_empty(method: &str, path: &str, token: &str, body: Option<&Value>) -> Result<(), ApiError> {
    let response = request(method, path, token, body)?;
    if (200..300).contains(&response.status) {
        Ok(())
    } else {
        Err(decode_error(response))
    }
}

pub fn load_application(token: &str) -> Result<Application, ApiError> {
    let value = send_json(
        "GET",
        &format!("{API_V10}/oauth2/applications/@me"),
        token,
        None,
    )?;
    let payload =
        serde_json::from_value::<ApplicationPayload>(value).map_err(|error| ApiError {
            status: None,
            code: None,
            message: format!("No se pudieron interpretar los datos de la aplicación: {error}"),
        })?;
    let owner_id = payload
        .owner
        .map(|owner| owner.id)
        .or_else(|| payload.team.map(|team| team.owner_user_id))
        .ok_or_else(|| ApiError {
            status: None,
            code: None,
            message: "Discord no indicó el propietario de la aplicación.".to_owned(),
        })?;
    Ok(Application {
        id: payload.id,
        name: payload.name,
        owner_id,
        flags: payload.flags,
    })
}

pub fn load_widget_configs(token: &str, application_id: &str) -> Result<Value, ApiError> {
    send_json(
        "GET",
        &format!("{API_V10}/applications/{application_id}/widget-configs"),
        token,
        None,
    )
}

pub fn apply_identity(
    token: &str,
    application_id: &str,
    owner_id: &str,
    sample_data: &Value,
) -> Result<(), ApiError> {
    send_empty(
        "PATCH",
        &format!("{API_V9}/applications/{application_id}/users/{owner_id}/identities/0/profile"),
        token,
        Some(sample_data),
    )
}

pub fn publish_widget(token: &str, application_id: &str, config_id: &str) -> Result<(), ApiError> {
    send_empty(
        "POST",
        &format!("{API_V10}/applications/{application_id}/widget-configs/{config_id}/publish"),
        token,
        None,
    )
}
