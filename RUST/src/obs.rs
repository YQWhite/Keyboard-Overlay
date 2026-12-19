use base64::{Engine as _, engine::general_purpose::STANDARD};
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};
use tungstenite::{Message, WebSocket};

pub const WINDOW_TITLE: &str = "Keyloom OBS Output";
const SOURCE: &str = "Keyloom · 原生按键";
const FILTER: &str = "Keyloom · 透明背景";

#[derive(Clone)]
pub struct Connection {
    pub host: String,
    pub port: u16,
    pub password: String,
}
pub enum Command {
    Verify(Connection),
    Install {
        connection: Connection,
        scene: String,
        width: u32,
        height: u32,
    },
    Shutdown,
}
pub enum Event {
    Verified {
        version: String,
        scenes: Vec<String>,
    },
    Installed(String),
    Error(String),
}
pub struct Worker {
    pub tx: Sender<Command>,
    pub rx: Receiver<Event>,
}
impl Worker {
    pub fn start(ctx: egui::Context) -> Self {
        let (tx, commands) = unbounded();
        let (events, rx) = unbounded();
        std::thread::spawn(move || {
            while let Ok(command) = commands.recv() {
                if matches!(command, Command::Shutdown) {
                    break;
                }
                let result = match command {
                    Command::Verify(connection) => verify(&connection),
                    Command::Install {
                        connection,
                        scene,
                        width,
                        height,
                    } => install(&connection, &scene, width, height),
                    Command::Shutdown => unreachable!(),
                };
                let _ = events.send(result.unwrap_or_else(Event::Error));
                crate::input::wake(&ctx);
            }
        });
        Self { tx, rx }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

pub fn authentication(password: &str, salt: &str, challenge: &str) -> String {
    let secret = STANDARD.encode(Sha256::digest(format!("{password}{salt}")));
    STANDARD.encode(Sha256::digest(format!("{secret}{challenge}")))
}
struct Client {
    socket: WebSocket<TcpStream>,
    sequence: u64,
}
impl Client {
    fn connect(connection: &Connection) -> Result<Self, String> {
        if connection.host.contains(['/', '@', '?', '#']) {
            return Err("OBS 地址只填写主机名或 IP，不要填写 ws:// 前缀。".into());
        }
        let address = (connection.host.as_str(), connection.port)
            .to_socket_addrs()
            .map_err(|e| format!("地址解析失败：{e}"))?
            .next()
            .ok_or("OBS 地址为空")?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(4)).map_err(|e| {
            format!("无法连接 OBS：{e}。请在 OBS「工具 → WebSocket 服务器设置」中启用服务器。")
        })?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let url = format!("ws://{}:{}/", connection.host, connection.port);
        let (socket, _) = tungstenite::client(url.as_str(), stream)
            .map_err(|e| format!("WebSocket 握手失败：{e}"))?;
        let mut client = Self {
            socket,
            sequence: 0,
        };
        let hello = client.receive()?;
        if hello["op"] != 0 {
            return Err("OBS 没有返回 v5 Hello 消息，请使用 OBS 28 或更新版本。".into());
        }
        let mut identify = json!({"rpcVersion": 1, "eventSubscriptions": 0});
        if let Some(auth) = hello["d"]["authentication"].as_object() {
            let salt = auth
                .get("salt")
                .and_then(Value::as_str)
                .ok_or("OBS 验证缺少 salt")?;
            let challenge = auth
                .get("challenge")
                .and_then(Value::as_str)
                .ok_or("OBS 验证缺少 challenge")?;
            identify["authentication"] =
                authentication(&connection.password, salt, challenge).into();
        }
        client.send(json!({"op": 1, "d": identify}))?;
        if client.receive()?["op"] != 2 {
            return Err("OBS 验证失败，请检查密码。".into());
        }
        Ok(client)
    }
    fn send(&mut self, value: Value) -> Result<(), String> {
        self.socket
            .send(Message::Text(value.to_string().into()))
            .map_err(|e| format!("OBS 发送失败：{e}"))
    }
    fn receive(&mut self) -> Result<Value, String> {
        loop {
            match self
                .socket
                .read()
                .map_err(|e| format!("OBS 响应失败（请检查密码和服务器状态）：{e}"))?
            {
                Message::Text(text) => {
                    return serde_json::from_str(&text)
                        .map_err(|e| format!("OBS 响应格式不正确：{e}"));
                }
                Message::Close(_) => return Err("OBS 已断开连接，请检查 WebSocket 密码。".into()),
                _ => {}
            }
        }
    }
    fn request(&mut self, kind: &str, data: Value) -> Result<Value, String> {
        self.sequence += 1;
        let id = format!("keyloom-{}", self.sequence);
        self.send(
            json!({"op": 6, "d": {"requestType": kind, "requestId": id, "requestData": data}}),
        )?;
        for _ in 0..128 {
            let message = self.receive()?;
            if message["op"] != 7 || message["d"]["requestId"] != id {
                continue;
            }
            let d = &message["d"];
            if !d["requestStatus"]["result"].as_bool().unwrap_or(false) {
                return Err(format!(
                    "OBS {kind} 失败：{}（{}）",
                    d["requestStatus"]["comment"].as_str().unwrap_or("未知错误"),
                    d["requestStatus"]["code"]
                ));
            }
            return Ok(d["responseData"].clone());
        }
        Err("OBS 响应过多，未收到对应请求的结果。".into())
    }
}
fn verify(connection: &Connection) -> Result<Event, String> {
    let mut client = Client::connect(connection)?;
    let version = client.request("GetVersion", json!({}))?["obsVersion"]
        .as_str()
        .unwrap_or("未知版本")
        .to_string();
    let scenes = client.request("GetSceneList", json!({}))?["scenes"]
        .as_array()
        .ok_or("OBS 场景列表格式不正确")?
        .iter()
        .filter_map(|s| s["sceneName"].as_str().map(str::to_string))
        .collect();
    let _ = client.socket.close(None);
    Ok(Event::Verified { version, scenes })
}
fn capture_window_id() -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClassNameW};
    let title: Vec<u16> = format!("{WINDOW_TITLE}\0").encode_utf16().collect();
    let mut class = [0u16; 256];
    let len = unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            0
        } else {
            GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32)
        }
    };
    let class = if len > 0 {
        String::from_utf16_lossy(&class[..len as usize])
    } else {
        "winit window".into()
    };
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "keyloom.exe".into());
    format!("{WINDOW_TITLE}:{class}:{exe}")
}
fn install(connection: &Connection, scene: &str, width: u32, height: u32) -> Result<Event, String> {
    let mut client = Client::connect(connection)?;
    let scene = if scene.is_empty() {
        client.request("GetCurrentProgramScene", json!({}))?["currentProgramSceneName"]
            .as_str()
            .ok_or("OBS 没有当前场景")?
            .to_string()
    } else {
        scene.into()
    };
    let inputs = client.request("GetInputList", json!({}))?;
    let existing = inputs["inputs"]
        .as_array()
        .and_then(|list| list.iter().find(|v| v["inputName"] == SOURCE));
    if let Some(input) = existing
        && input["unversionedInputKind"]
            .as_str()
            .or(input["inputKind"].as_str())
            != Some("window_capture")
    {
        return Err(format!(
            "OBS 已有同名的非窗口捕获源「{SOURCE}」，请先重命名该源。"
        ));
    }
    let settings = json!({"window": capture_window_id(), "method": 2, "priority": 0, "cursor": false, "client_area": true, "capture_audio": false});
    if existing.is_some() {
        client.request(
            "SetInputSettings",
            json!({"inputName": SOURCE, "inputSettings": settings, "overlay": true}),
        )?;
    } else {
        client.request("CreateInput", json!({"sceneName": scene, "inputName": SOURCE, "inputKind": "window_capture", "inputSettings": settings, "sceneItemEnabled": true}))?;
    }
    let items = client.request("GetSceneItemList", json!({"sceneName": scene}))?;
    let item = items["sceneItems"]
        .as_array()
        .and_then(|list| list.iter().find(|v| v["sourceName"] == SOURCE))
        .map(|v| v["sceneItemId"].clone());
    let item = if let Some(id) = item {
        id
    } else {
        client.request(
            "CreateSceneItem",
            json!({"sceneName": scene, "sourceName": SOURCE, "sceneItemEnabled": true}),
        )?["sceneItemId"]
            .clone()
    };
    let filters = client.request("GetSourceFilterList", json!({"sourceName": SOURCE}))?;
    let filter_exists = filters["filters"]
        .as_array()
        .is_some_and(|list| list.iter().any(|f| f["filterName"] == FILTER));
    let key_settings =
        json!({"key_color_type": "green", "similarity": 80, "smoothness": 20, "spill": 30});
    if filter_exists {
        client.request(
            "SetSourceFilterSettings",
            json!({"sourceName": SOURCE, "filterName": FILTER, "filterSettings": key_settings}),
        )?;
    } else {
        let kinds = client.request("GetSourceFilterKindList", json!({}))?;
        let kind = if kinds["sourceFilterKinds"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "chroma_key_filter_v2"))
        {
            "chroma_key_filter_v2"
        } else {
            "chroma_key_filter"
        };
        client.request("CreateSourceFilter", json!({"sourceName": SOURCE, "filterName": FILTER, "filterKind": kind, "filterSettings": key_settings}))?;
    }
    client.request(
        "SetSceneItemEnabled",
        json!({"sceneName": scene, "sceneItemId": item, "sceneItemEnabled": true}),
    )?;
    client.request("SetSceneItemTransform", json!({"sceneName": scene, "sceneItemId": item, "sceneItemTransform": {
        "positionX": 0.0, "positionY": 0.0, "alignment": 5, "boundsType": "OBS_BOUNDS_SCALE_INNER", "boundsAlignment": 0,
        "boundsWidth": width, "boundsHeight": height, "cropLeft": 0, "cropRight": 0, "cropTop": 0, "cropBottom": 0
    }}))?;
    let _ = client.socket.close(None);
    Ok(Event::Installed(format!(
        "已添加到场景「{scene}」，窗口捕获与透明背景滤镜已配置。"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installing_new_and_existing_sources_is_idempotent() {
        for existing in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut socket = tungstenite::accept(stream).unwrap();
                socket
                    .send(Message::Text(
                        json!({"op":0,"d":{"rpcVersion":1}}).to_string().into(),
                    ))
                    .unwrap();
                let _ = socket.read().unwrap();
                socket
                    .send(Message::Text(
                        json!({"op":2,"d":{"negotiatedRpcVersion":1}})
                            .to_string()
                            .into(),
                    ))
                    .unwrap();
                let mut requests = Vec::new();
                loop {
                    let message = socket.read().unwrap();
                    if matches!(message, Message::Close(_)) {
                        break;
                    }
                    let request: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                    let kind = request["d"]["requestType"].as_str().unwrap();
                    requests.push(kind.to_string());
                    let data = match kind {
                        "GetCurrentProgramScene" => json!({"currentProgramSceneName":"Live"}),
                        "GetInputList" => {
                            json!({"inputs": if existing { json!([{"inputName":SOURCE,"unversionedInputKind":"window_capture"}]) } else { json!([]) }})
                        }
                        "GetSceneItemList" => {
                            json!({"sceneItems":[{"sourceName":SOURCE,"sceneItemId":9}]})
                        }
                        "GetSourceFilterList" => {
                            json!({"filters": if existing { json!([{"filterName":FILTER}]) } else { json!([]) }})
                        }
                        "GetSourceFilterKindList" => {
                            json!({"sourceFilterKinds":["chroma_key_filter_v2"]})
                        }
                        "CreateInput" | "SetInputSettings" => {
                            assert_eq!(request["d"]["requestData"]["inputSettings"]["method"], 2);
                            json!({})
                        }
                        "CreateSourceFilter" => {
                            assert_eq!(
                                request["d"]["requestData"]["filterKind"],
                                "chroma_key_filter_v2"
                            );
                            json!({})
                        }
                        "SetSourceFilterSettings" | "SetSceneItemEnabled" => json!({}),
                        "SetSceneItemTransform" => {
                            assert_eq!(
                                request["d"]["requestData"]["sceneItemTransform"]["boundsWidth"],
                                1920
                            );
                            json!({})
                        }
                        _ => panic!("unexpected OBS request: {kind}"),
                    };
                    socket.send(Message::Text(json!({"op":7,"d":{"requestId":request["d"]["requestId"],"requestStatus":{"result":true},"responseData":data}}).to_string().into())).unwrap();
                }
                requests
            });
            let result = install(
                &Connection {
                    host: "127.0.0.1".into(),
                    port,
                    password: String::new(),
                },
                "",
                1920,
                1080,
            )
            .unwrap();
            assert!(matches!(result, Event::Installed(_)));
            let requests = server.join().unwrap();
            assert_eq!(requests.iter().any(|s| s == "CreateInput"), !existing);
            assert_eq!(
                requests.iter().any(|s| s == "CreateSourceFilter"),
                !existing
            );
            assert!(!requests.iter().any(|s| s == "CreateSceneItem"));
        }
    }
    #[test]
    fn websocket_v5_authentication_and_response_matching() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            socket
                .send(Message::Text(
                    json!({"op":0,"d":{"authentication":{"salt":"salt","challenge":"challenge"}}})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            let identify: Value =
                serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(
                identify["d"]["authentication"],
                authentication("secret", "salt", "challenge")
            );
            socket
                .send(Message::Text(
                    json!({"op":2,"d":{"negotiatedRpcVersion":1}})
                        .to_string()
                        .into(),
                ))
                .unwrap();
            let request: Value =
                serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
            socket.send(Message::Text(json!({"op":7,"d":{"requestId":"unrelated","requestStatus":{"result":true},"responseData":{}}}).to_string().into())).unwrap();
            socket.send(Message::Text(json!({"op":7,"d":{"requestId":request["d"]["requestId"],"requestStatus":{"result":true},"responseData":{"obsVersion":"32.0"}}}).to_string().into())).unwrap();
        });
        let mut client = Client::connect(&Connection {
            host: "127.0.0.1".into(),
            port,
            password: "secret".into(),
        })
        .unwrap();
        assert_eq!(
            client.request("GetVersion", json!({})).unwrap()["obsVersion"],
            "32.0"
        );
        server.join().unwrap();
    }
}
