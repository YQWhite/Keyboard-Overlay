use crate::{
    input::{self, Action, Input, InputEvent},
    layout::{self, TrackDrag},
    model::*,
    native, obs,
    pacing::FrameMeter,
    render::{self, Scene},
    storage::{self, Paths},
    tray::{self, Tray},
};
use egui::{
    Align, Align2, Color32, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, ViewportCommand, ViewportId, pos2, vec2,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

const BG: Color32 = Color32::from_rgb(16, 20, 27);
const CARD: Color32 = Color32::from_rgb(23, 29, 38);
const BORDER: Color32 = Color32::from_rgb(41, 51, 64);
const TEXT: Color32 = Color32::from_rgb(229, 236, 241);
const MUTED: Color32 = Color32::from_rgb(134, 151, 168);
const MINT: Color32 = Color32::from_rgb(85, 222, 195);
const LILAC: Color32 = Color32::from_rgb(165, 144, 255);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Layout,
    Tracks,
    Style,
    Stream,
    Stats,
    Settings,
}
impl Page {
    const ALL: [Self; 6] = [
        Self::Layout,
        Self::Tracks,
        Self::Style,
        Self::Stream,
        Self::Stats,
        Self::Settings,
    ];
    fn name(self) -> &'static str {
        match self {
            Self::Layout => "布局工作台",
            Self::Tracks => "轨道与按键",
            Self::Style => "外观与动效",
            Self::Stream => "直播输出",
            Self::Stats => "按键统计",
            Self::Settings => "偏好设置",
        }
    }
    fn subtitle(self) -> &'static str {
        match self {
            Self::Layout => "让每一次操作，都落在恰好的位置。",
            Self::Tracks => "一个按键，多条轨道。每一处都可以有自己的表达。",
            Self::Style => "从一抹颜色，到按下与松开的每一帧。",
            Self::Stream => "专为直播准备的独立原生输出。",
            Self::Stats => "记录节奏，了解你的操作习惯。",
            Self::Settings => "按你的习惯，让键流安静地待在身边。",
        }
    }
}

pub struct KeyloomApp {
    owner: Weak<Mutex<KeyloomApp>>,
    render_rate: Arc<AtomicU32>,
    config: Config,
    observed: Config,
    saved: Config,
    history: VecDeque<Config>,
    redo: Vec<Config>,
    navigating: bool,
    paths: Paths,
    engine: Engine,
    input: Input,
    tray: Option<Tray>,
    obs: obs::Worker,
    page: Page,
    selected: Option<u64>,
    start: Instant,
    last_edit: f64,
    last_save: f64,
    last_stats_save: f64,
    last_poll: f64,
    last_monitor_poll: f64,
    toast: String,
    toast_until: f64,
    notice: String,
    input_status: String,
    input_warnings: Vec<String>,
    hidden: bool,
    quitting: bool,
    initial_visibility: bool,
    monitors: Vec<input::Monitor>,
    grid: bool,
    snap: bool,
    live: bool,
    demo: bool,
    drag_start: Option<TrackDrag>,
    capture: Option<(u64, usize, f64)>,
    delete_track: Option<u64>,
    reset_stats: bool,
    obs_password: String,
    obs_status: String,
    obs_scenes: Vec<String>,
    obs_busy: bool,
    install_at: Option<f64>,
    gpu: String,
    desktop_frames: Arc<FrameMeter>,
    obs_frames: Arc<FrameMeter>,
    icon: egui::TextureHandle,
    smoke: bool,
    screenshot_requested: bool,
    smoke_stage: u8,
}

impl KeyloomApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        let paths = Paths::new();
        let args: Vec<String> = std::env::args().collect();
        let smoke = args.iter().any(|a| a == "--smoke-test");
        let (mut config, stats, notice) = if smoke {
            (Config::default(), Stats::default(), String::new())
        } else {
            paths.load()
        };
        let page = args
            .iter()
            .find_map(|a| a.strip_prefix("--page="))
            .map(|v| match v {
                "tracks" => Page::Tracks,
                "style" => Page::Style,
                "stream" => Page::Stream,
                "stats" => Page::Stats,
                "settings" => Page::Settings,
                _ => Page::Layout,
            })
            .unwrap_or(Page::Layout);
        if smoke {
            config = Config::default();
            config.output.desktop = true;
            config.output.obs = true;
        }
        let input = Input::start(cc.egui_ctx.clone());
        input.set_keys(config.keys());
        let (tray, tray_error) = match Tray::new(
            cc.egui_ctx.clone(),
            config.output.desktop,
            config.output.obs,
        ) {
            Ok(t) => (Some(t), String::new()),
            Err(e) => (None, format!("托盘创建失败：{e}；关闭窗口将退出程序。")),
        };
        if tray.is_none() {
            config.output.close_to_tray = false;
            config.output.start_hidden = false;
        }
        let image = image::load_from_memory(include_bytes!("../assets/keyloom.png"))
            .unwrap()
            .into_rgba8();
        let icon = cc.egui_ctx.load_texture(
            "keyloom-logo",
            egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            ),
            Default::default(),
        );
        let gpu = cc
            .gl
            .as_ref()
            .map(|gl| {
                use eframe::glow::HasContext;
                // eframe makes this context current before calling AppCreator.
                unsafe {
                    format!(
                        "{} · OpenGL {}",
                        gl.get_parameter_string(eframe::glow::RENDERER),
                        gl.get_parameter_string(eframe::glow::VERSION)
                    )
                }
            })
            .unwrap_or_else(|| "OpenGL".into());
        let selected = config.tracks.first().map(|t| t.id);
        let observed = config.clone();
        let saved = config.clone();
        let start = Instant::now();
        Self {
            owner: Weak::new(),
            render_rate: Arc::new(AtomicU32::new(1)),
            config,
            observed,
            saved,
            history: VecDeque::new(),
            redo: vec![],
            navigating: false,
            paths,
            engine: Engine {
                stats,
                ..Engine::default()
            },
            input,
            tray,
            obs: obs::Worker::start(cc.egui_ctx.clone()),
            page,
            selected,
            start,
            last_edit: -10.0,
            last_save: 0.0,
            last_stats_save: 0.0,
            last_poll: 0.0,
            last_monitor_poll: 0.0,
            toast: tray_error,
            toast_until: 20.0,
            notice,
            input_status: "正在启动全局输入监听…".into(),
            input_warnings: vec![],
            hidden: false,
            quitting: false,
            initial_visibility: true,
            monitors: input::monitors(),
            grid: true,
            snap: true,
            live: false,
            demo: smoke,
            drag_start: None,
            capture: None,
            delete_track: None,
            reset_stats: false,
            obs_password: String::new(),
            obs_status: "尚未验证 OBS 连接".into(),
            obs_scenes: vec![],
            obs_busy: false,
            install_at: None,
            gpu,
            desktop_frames: FrameMeter::new(start),
            obs_frames: FrameMeter::new(start),
            icon,
            smoke,
            screenshot_requested: false,
            smoke_stage: 0,
        }
    }
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    fn refresh_hz(&self) -> u32 {
        self.monitors[self.config.output.monitor.min(self.monitors.len() - 1)].refresh_hz
    }
    fn frame_limit(&self) -> u32 {
        self.config.output.frame_limit(self.refresh_hz())
    }
    fn sync_frame_clock(&self) {
        crate::pacing::set_limit(self.frame_limit());
        // An enabled output stays at the chosen rate, including with no keys held.
        let rate = if self.config.output.desktop || self.config.output.obs {
            self.frame_limit()
        } else {
            1
        };
        if self.render_rate.swap(rate, Ordering::Relaxed) != rate {
            input::wake_clock();
        }
    }
    fn notify(&mut self, text: impl Into<String>) {
        self.toast = text.into();
        self.toast_until = self.now() + 5.0;
    }
    fn switch_page(&mut self, page: Page, ctx: &egui::Context) {
        if self.page != page {
            self.page = page;
            ctx.animate_bool_with_time(egui::Id::new("page-transition"), false, 0.0);
        }
    }
    fn selected_index(&self) -> Option<usize> {
        self.config
            .tracks
            .iter()
            .position(|t| Some(t.id) == self.selected)
    }
    fn scene(&self) -> Scene {
        let now = self.now();
        let mut scene = Scene {
            config: self.config.clone(),
            keys: self.engine.keys.clone(),
            stats: self.engine.stats.clone(),
            now,
        };
        if self.demo {
            for (i, key) in self.config.keys().enumerate() {
                let t = now + i as f64 * 0.19;
                let cycle = (t / 3.4).floor();
                let phase = t % 3.4;
                let start = now - phase;
                // Demonstrate sustained holds as well as short taps.
                let hold = if i % 3 == 0 { 2.4 } else { 0.22 };
                let end = if phase < hold {
                    None
                } else {
                    Some(start + hold)
                };
                scene.keys.insert(
                    key.into(),
                    Activity {
                        down: phase < hold,
                        segments: VecDeque::from([Segment { start, end }]),
                        recent: if phase < 1.0 {
                            VecDeque::from([start])
                        } else {
                            VecDeque::new()
                        },
                        last: Some(end.unwrap_or(start)),
                        shown_at: start,
                        session: cycle as u64 + 1,
                    },
                );
            }
        }
        scene
    }
    fn show(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
    }
    fn hide(&mut self, ctx: &egui::Context) {
        if self.tray.is_some() {
            self.hidden = true;
            self.cancel_capture();
            self.save_now();
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        }
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Desktop => self.config.output.desktop = !self.config.output.desktop,
            Action::Obs => self.config.output.obs = !self.config.output.obs,
            Action::Show => self.show(ctx),
        }
    }
    fn cancel_capture(&mut self) {
        self.capture = None;
        self.input.capture.store(false, Ordering::Relaxed);
    }
    fn add_track(&mut self) {
        let id = self.config.next_id();
        self.config.tracks.push(Track {
            id,
            name: format!("轨道 {id:02}"),
            ..Track::default()
        });
        self.selected = Some(id);
        self.notify("已添加轨道。拖动画布中的轨道，或在右侧设置位置。");
    }
    fn duplicate_track(&mut self) {
        if let Some(index) = self.selected_index() {
            let mut t = self.config.tracks[index].clone();
            t.id = self.config.next_id();
            t.name.push_str(" · 副本");
            t.x = (t.x + 4.0).min(95.0);
            t.y = (t.y - 6.0).max(5.0);
            self.selected = Some(t.id);
            self.config.tracks.push(t);
            self.notify("已复制轨道；同一按键会在两条轨道同时显示。");
        }
    }
    fn undo(&mut self) {
        if let Some(config) = self.history.pop_back() {
            self.redo.push(self.config.clone());
            self.config = config;
            self.navigating = true;
            self.notify("已撤销上一次编辑");
        }
    }
    fn redo(&mut self) {
        if let Some(config) = self.redo.pop() {
            self.history.push_back(self.config.clone());
            self.config = config;
            self.navigating = true;
            self.notify("已重做");
        }
    }
    fn save_now(&mut self) {
        if self.smoke {
            return;
        }
        if self.config != self.saved {
            match self.paths.save_config(&self.config) {
                Ok(()) => {
                    self.saved = self.config.clone();
                    self.last_save = self.now();
                }
                Err(e) => {
                    self.last_save = self.now();
                    self.notify(format!("配置保存失败：{e}"));
                }
            }
        }
        if self.engine.dirty {
            match self.paths.save_stats(&self.engine.stats) {
                Ok(()) => self.engine.dirty = false,
                Err(e) => self.notify(format!("统计保存失败：{e}")),
            }
            self.last_stats_save = self.now();
        }
    }
    fn sync_edits(&mut self) {
        let now = self.now();
        if self.config != self.observed {
            if !self.navigating {
                if now - self.last_edit > 0.45 {
                    self.history.push_back(self.observed.clone());
                }
                if self.history.len() > 50 {
                    self.history.pop_front();
                }
                self.redo.clear();
            }
            self.navigating = false;
            self.last_edit = now;
            self.observed = self.config.clone();
            self.input.set_keys(self.config.keys());
            if let Some(tray) = &self.tray {
                tray.sync(self.config.output.desktop, self.config.output.obs);
            }
            if self.selected_index().is_none() {
                self.selected = self.config.tracks.first().map(|t| t.id);
            }
        }
        if (self.config != self.saved && now - self.last_edit > 0.7 && now - self.last_save > 3.0)
            || (self.engine.dirty && now - self.last_stats_save > 5.0)
        {
            self.save_now();
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let now = self.now();
        let events: Vec<_> = self.input.rx.try_iter().collect();
        for event in events {
            match event {
                InputEvent::Key { key, down, at } => {
                    if down
                        && let Some((track, index, armed)) = self.capture
                        && now > armed
                    {
                        if key == "ESC" {
                            self.cancel_capture();
                            self.notify("已取消按键录入");
                            continue;
                        }
                        if let Some(binding) = self
                            .config
                            .tracks
                            .iter_mut()
                            .find(|t| t.id == track)
                            .and_then(|t| t.keys.get_mut(index))
                        {
                            binding.key = key.clone();
                        }
                        self.cancel_capture();
                        self.notify(format!("已绑定 {key}"));
                        continue;
                    }
                    self.engine.event(
                        &key,
                        down,
                        at.saturating_duration_since(self.start).as_secs_f64(),
                        &self.config,
                    );
                }
                InputEvent::Action(action) => self.action(action, ctx),
                InputEvent::Status(status) => self.input_status = status,
                InputEvent::Warning(warning) => self.input_warnings.push(warning),
            }
        }
        if let Some((_, _, armed)) = self.capture
            && now - armed > 10.0
        {
            self.cancel_capture();
            self.notify("按键录入已超时，请重新点击录入。");
        }
        let commands: Vec<_> = self
            .tray
            .as_ref()
            .map(|t| t.rx.try_iter().collect())
            .unwrap_or_default();
        for command in commands {
            match command {
                tray::Command::Show => self.show(ctx),
                tray::Command::Desktop => self.action(Action::Desktop, ctx),
                tray::Command::Obs => self.action(Action::Obs, ctx),
                tray::Command::Quit => {
                    self.quitting = true;
                    self.save_now();
                    self.show(ctx);
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
        for event in self.obs.rx.try_iter().collect::<Vec<_>>() {
            self.obs_busy = false;
            match event {
                obs::Event::Verified { version, scenes } => {
                    self.obs_status = format!("验证成功 · OBS {version}");
                    self.obs_scenes = scenes;
                    self.notify("OBS 连接验证成功，场景列表已更新。");
                }
                obs::Event::Installed(message) => {
                    self.obs_status = message.clone();
                    self.notify(message);
                }
                obs::Event::Error(message) => {
                    self.obs_status = message.clone();
                    self.notify(message);
                }
            }
        }
        if self.install_at.is_some_and(|t| now >= t) {
            self.install_at = None;
            let _ = self.obs.tx.send(obs::Command::Install {
                connection: self.connection(),
                scene: self.config.output.obs_scene.clone(),
                width: self.config.output.canvas_width,
                height: self.config.output.canvas_height,
            });
        }
        if now - self.last_poll > 0.3 {
            self.last_poll = now;
            let stuck: Vec<_> = self
                .engine
                .keys
                .iter()
                .filter(|(key, a)| a.down && !Input::is_pressed(key))
                .map(|(k, _)| k.clone())
                .collect();
            for key in stuck {
                self.engine.event(&key, false, now, &self.config);
            }
            self.engine.prune(now);
        }
        if now - self.last_monitor_poll > 5.0 {
            self.last_monitor_poll = now;
            self.monitors = input::monitors();
        }
    }
    fn connection(&self) -> obs::Connection {
        obs::Connection {
            host: self.config.output.obs_host.trim().into(),
            port: self.config.output.obs_port,
            password: self.obs_password.clone(),
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sidebar")
            .exact_width(188.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(19, 25, 33))
                    .inner_margin(Margin::symmetric(14, 22)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(39.0, 39.0)));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("KEYLOOM").strong().size(19.0).color(TEXT));
                        ui.label(RichText::new("键 流   /   NATIVE").size(11.0).color(MUTED));
                    });
                });
                ui.add_space(34.0);
                ui.label(RichText::new("  工 作 空 间").size(10.0).color(MUTED));
                ui.add_space(10.0);
                for (i, page) in Page::ALL.iter().enumerate() {
                    if i == 3 {
                        ui.add_space(15.0);
                        ui.label(RichText::new("  输 出 与 管 理").size(10.0).color(MUTED));
                        ui.add_space(10.0);
                    }
                    let selected = self.page == *page;
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                    let hover = ctx.animate_bool_with_time(
                        response.id,
                        response.hovered() || selected,
                        0.13,
                    );
                    let fill = CARD
                        .lerp_to_gamma(
                            Color32::from_rgb(33, 61, 60),
                            if selected { 0.8 } else { 0.2 },
                        )
                        .gamma_multiply(hover);
                    ui.painter().rect_filled(rect, 8, fill);
                    if selected {
                        ui.painter().rect_filled(
                            Rect::from_min_size(rect.left_top() + vec2(0.0, 11.0), vec2(3.0, 22.0)),
                            2,
                            MINT,
                        );
                    }
                    nav_icon(
                        ui.painter(),
                        rect.left_center() + vec2(22.0, 0.0),
                        i,
                        if selected { MINT } else { MUTED },
                    );
                    ui.painter().text(
                        rect.left_center() + vec2(43.0, 0.0),
                        Align2::LEFT_CENTER,
                        page.name(),
                        FontId::proportional(14.0),
                        if selected { MINT } else { TEXT },
                    );
                    if response.clicked() {
                        self.cancel_capture();
                        self.switch_page(*page, ctx);
                    }
                    ui.add_space(4.0);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new(concat!(
                            "v",
                            env!("CARGO_PKG_VERSION"),
                            "   ·   Rust / OpenGL"
                        ))
                        .color(MUTED)
                        .size(10.0),
                    );
                    ui.add_space(12.0);
                    if ui
                        .add_enabled(
                            self.tray.is_some(),
                            egui::Button::new("收起到托盘     ↘").min_size(vec2(160.0, 34.0)),
                        )
                        .clicked()
                    {
                        self.hide(ctx);
                    }
                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        status_dot(ui, self.config.output.obs, LILAC);
                        ui.label(
                            RichText::new(if self.config.output.obs {
                                "OBS 输出中"
                            } else {
                                "OBS 未启用"
                            })
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                    ui.horizontal(|ui| {
                        status_dot(ui, self.config.output.desktop, MINT);
                        ui.label(
                            RichText::new(if self.config.output.desktop {
                                "桌面覆盖已启用"
                            } else {
                                "桌面覆盖已关闭"
                            })
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                });
            });
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(self.page.name())
                        .size(26.0)
                        .strong()
                        .color(TEXT),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(self.page.subtitle()).size(12.0).color(MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(if self.config.output.desktop {
                            "●  桌面覆盖  开"
                        } else {
                            "○  桌面覆盖  关"
                        })
                        .fill(if self.config.output.desktop {
                            Color32::from_rgb(28, 65, 59)
                        } else {
                            CARD
                        })
                        .min_size(vec2(144.0, 36.0)),
                    )
                    .clicked()
                {
                    self.config.output.desktop = !self.config.output.desktop;
                }
                ui.label(
                    RichText::new(if self.config == self.saved {
                        "已自动保存"
                    } else {
                        "正在保存…"
                    })
                    .size(11.0)
                    .color(MUTED),
                );
            });
        });
        ui.add_space(22.0);
        if !self.notice.is_empty() {
            card().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&self.notice).color(MINT).size(12.0));
                    if ui.small_button("知道了").clicked() {
                        self.notice.clear();
                    }
                });
            });
            ui.add_space(12.0);
        }
    }
    fn layout_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if accent_button(ui, "+ 新建轨道").clicked() {
                self.add_track();
            }
            if ui
                .add_enabled(!self.history.is_empty(), egui::Button::new("撤销"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(!self.redo.is_empty(), egui::Button::new("重做"))
                .on_hover_text("Ctrl+Shift+Z")
                .clicked()
            {
                self.redo();
            }
            ui.add_space(8.0);
            ui.checkbox(&mut self.grid, "网格");
            ui.checkbox(&mut self.snap, "吸附")
                .on_hover_text("拖动时按住 Ctrl 可临时取消吸附，松开恢复");
            ui.label(RichText::new("按住 Ctrl 自由拖动").size(11.0).color(MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut self.live, "实时预览");
            });
        });
        ui.add_space(16.0);
        let total = ui.available_width();
        let inspector = 230.0;
        let stage_width = (total - inspector - 16.0).max(200.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(stage_width, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                let stage_height = (stage_width * self.config.output.canvas_height as f32 / self.config.output.canvas_width as f32).clamp(200.0, 490.0);
                let (rect, _) = ui.allocate_exact_size(vec2(stage_width, stage_height), Sense::hover());
                render::grid(ui.painter(), rect, self.config.output.canvas_width, self.config.output.canvas_height, self.grid);
                let scene = self.scene();
                let transform = render::paint(ui.painter(), rect.shrink(1.0), &scene, !self.live);
                let mut drag = None;
                for track in &scene.config.tracks {
                    let hit = render::bounds(track, &scene, transform);
                    let response = ui.interact(hit.intersect(rect), egui::Id::new(("track", track.id)), Sense::click_and_drag());
                    let selected = Some(track.id) == self.selected;
                    if response.clicked() || response.drag_started() { self.selected = Some(track.id); }
                    if response.drag_started() && let Some(pointer_origin) = ui.input(|i| i.pointer.press_origin()) {
                        self.drag_start = Some(TrackDrag::new(track.id, track.x, track.y, pointer_origin));
                    }
                    if response.dragged() && let Some(pointer) = response.interact_pointer_pos() { drag = Some((track.id, pointer)); }
                    if response.drag_stopped() { self.drag_start = None; }
                    if selected || response.hovered() {
                        let color = if selected { MINT } else { MUTED };
                        let p = ui.painter().with_clip_rect(rect);
                        p.rect_stroke(hit, 5, Stroke::new(1.0_f32, color.gamma_multiply(0.8)), StrokeKind::Outside);
                        p.text(hit.left_top() - vec2(0.0, 7.0), Align2::LEFT_BOTTOM,
                            format!("{}{}", track.name, if track.enabled { "" } else { " · 已停用" }), FontId::proportional(10.0), color);
                    }
                }
                if let Some((id, pointer)) = drag && let Some(state) = &self.drag_start && state.id == id {
                    let position = state.position(pointer, transform.rect.size());
                    let mut x = position.x;
                    let mut y = position.y;
                    let ctrl = ui.input(|i| i.modifiers.ctrl);
                    if self.snap {
                        let mut xs = vec![5.0, 50.0, 95.0]; let mut ys = vec![5.0, 50.0, 95.0];
                        for track in &self.config.tracks { if track.id != id { xs.extend([track.x, 100.0 - track.x]); ys.extend([track.y, 100.0 - track.y]); } }
                        if let Some(target) = layout::snap(x, &xs, 7.0 / transform.rect.width() * 100.0, self.snap, ctrl) {
                            x = target; let px = transform.rect.left() + x / 100.0 * transform.rect.width();
                            ui.painter().line_segment([pos2(px, rect.top()), pos2(px, rect.bottom())], Stroke::new(1.0_f32, MINT.gamma_multiply(0.6)));
                        }
                        if let Some(target) = layout::snap(y, &ys, 7.0 / transform.rect.height() * 100.0, self.snap, ctrl) {
                            y = target; let py = transform.rect.top() + y / 100.0 * transform.rect.height();
                            ui.painter().line_segment([pos2(rect.left(), py), pos2(rect.right(), py)], Stroke::new(1.0_f32, MINT.gamma_multiply(0.6)));
                        }
                    }
                    if let Some(track) = self.config.tracks.iter_mut().find(|t| t.id == id) { track.x = x; track.y = y; }
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{} × {}", self.config.output.canvas_width, self.config.output.canvas_height)).monospace().size(11.0).color(MUTED));
                    ui.separator(); ui.label(RichText::new(if self.live { "实时状态 · 与输出同步" } else { "编辑参考 · 显示隐藏按键" }).size(11.0).color(MINT));
                });
                ui.add_space(12.0);
                card().show(ui, |ui| {
                    ui.set_width(stage_width - 32.0);
                    ui.label(RichText::new("一份布局，三个画面").strong().color(TEXT));
                    ui.add_space(6.0);
                    muted(ui, "预览、桌面覆盖与 OBS 共用同一原生绘制器。任意屏幕比例均等比居中，不拉伸、不单独校正坐标。");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.selectable_label(self.demo, "演示按键动效").clicked() { self.demo = !self.demo; }
                        if self.demo { ui.label(RichText::new("仅预览 · 不计入统计").size(11.0).color(LILAC)); }
                    });
                });
            });
            ui.add_space(8.0);
            ui.allocate_ui_with_layout(vec2(inspector, ui.available_height()), Layout::top_down(Align::LEFT), |ui| {
                ui.set_width(inspector); self.inspector(ui, ctx);
            });
        });
    }
    fn inspector(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        card().show(ui, |ui| {
            ui.set_width(202.0);
            ui.label(RichText::new("轨道图层").strong());
            ui.add_space(10.0);
            for track in &self.config.tracks {
                let name = format!("{}  {}", if track.enabled { "●" } else { "○" }, track.name);
                if ui
                    .add_sized(
                        [ui.available_width(), 30.0],
                        egui::Button::new(name).selected(self.selected == Some(track.id)),
                    )
                    .clicked()
                {
                    self.selected = Some(track.id);
                }
                ui.add_space(3.0);
            }
            if self.config.tracks.is_empty() {
                muted(ui, "还没有轨道，点击新建开始。");
            }
        });
        ui.add_space(12.0);
        let Some(index) = self.selected_index() else {
            return;
        };
        card().show(ui, |ui| {
            ui.set_width(202.0);
            let track = &mut self.config.tracks[index];
            ui.horizontal(|ui| {
                ui.label(RichText::new("轨道属性").strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.checkbox(&mut track.enabled, "显示");
                });
            });
            ui.add_space(10.0);
            ui.text_edit_singleline(&mut track.name);
            ui.add_space(8.0);
            coordinate(ui, "水平 X", &mut track.x);
            coordinate(ui, "垂直 Y", &mut track.y);
            direction_combo(ui, &mut track.direction, "inspector-direction");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("水平居中").clicked() {
                    track.x = 50.0;
                }
                if ui.button("垂直居中").clicked() {
                    track.y = 50.0;
                }
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            if ui
                .add_sized(
                    [ui.available_width(), 32.0],
                    egui::Button::new("编辑此轨道的按键 →"),
                )
                .clicked()
            {
                self.switch_page(Page::Tracks, ctx);
            }
            ui.horizontal(|ui| {
                if ui.button("复制轨道").clicked() {
                    self.duplicate_track();
                }
                if ui
                    .button(RichText::new("删除").color(Color32::from_rgb(245, 141, 146)))
                    .clicked()
                {
                    self.delete_track = self.selected;
                }
            });
        });
    }
    fn tracks_page(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for track in &self.config.tracks {
                if ui
                    .selectable_label(self.selected == Some(track.id), &track.name)
                    .clicked()
                {
                    self.selected = Some(track.id);
                }
            }
            if ui.button("+ 轨道").clicked() {
                self.add_track();
            }
        });
        ui.add_space(18.0);
        let Some(index) = self.selected_index() else {
            muted(ui, "先新建一条轨道，再为它添加按键。");
            return;
        };
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("名称"); ui.add(egui::TextEdit::singleline(&mut self.config.tracks[index].name).desired_width(200.0));
                ui.add_space(12.0); ui.checkbox(&mut self.config.tracks[index].enabled, "启用轨道");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("复制轨道").clicked() { self.duplicate_track(); }
                    direction_combo(ui, &mut self.config.tracks[index].direction, "tracks-direction");
                });
            });
            ui.add_space(8.0); muted(ui, "支持字母、功能键、组合键修饰符、方向键和鼠标按钮。同一个按键可以绑定任意多条轨道。");
        });
        ui.add_space(12.0);
        let track_id = self.config.tracks[index].id;
        let len = self.config.tracks[index].keys.len();
        let mut remove = None;
        let mut swap = None;
        let mut arm = None;
        for key_index in 0..len {
            ui.push_id((track_id, key_index), |ui| {
                card().show(ui, |ui| {
                    let b = &mut self.config.tracks[index].keys[key_index];
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
                        let color = Color32::from_rgb(b.color[0], b.color[1], b.color[2]);
                        ui.painter().rect(
                            rect,
                            8,
                            color.gamma_multiply(0.12),
                            Stroke::new(1.0_f32, color.gamma_multiply(0.7)),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            &b.key,
                            FontId::proportional(if b.key.len() > 3 { 10.0 } else { 16.0 }),
                            color,
                        );
                        ui.add_space(8.0);
                        egui::ComboBox::from_id_salt("binding-key")
                            .selected_text(&b.key)
                            .width(90.0)
                            .height(280.0)
                            .show_ui(ui, |ui| {
                                for name in all_keys() {
                                    ui.selectable_value(&mut b.key, name.clone(), name);
                                }
                            });
                        let recording = self
                            .capture
                            .is_some_and(|(t, i, _)| t == track_id && i == key_index);
                        if ui
                            .button(if recording {
                                "按键中… Esc 取消"
                            } else {
                                "录入按键"
                            })
                            .clicked()
                        {
                            arm = Some(key_index);
                        }
                        ui.add_space(8.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut b.label)
                                .hint_text("显示名称（可选）")
                                .desired_width(130.0),
                        );
                        ui.color_edit_button_srgb(&mut b.color);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("移除").clicked() {
                                remove = Some(key_index);
                            }
                            if ui
                                .add_enabled(key_index + 1 < len, egui::Button::new("↓"))
                                .on_hover_text("下移")
                                .clicked()
                            {
                                swap = Some((key_index, key_index + 1));
                            }
                            if ui
                                .add_enabled(key_index > 0, egui::Button::new("↑"))
                                .on_hover_text("上移")
                                .clicked()
                            {
                                swap = Some((key_index, key_index - 1));
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut b.auto_hide, "参与自动隐藏");
                        ui.label(RichText::new("出现").size(11.0).color(MUTED));
                        motion_combo(ui, &mut b.show_motion, "show");
                        ui.label(RichText::new("消失").size(11.0).color(MUTED));
                        motion_combo(ui, &mut b.hide_motion, "hide");
                    });
                });
            });
            ui.add_space(9.0);
        }
        if let Some(i) = remove {
            self.cancel_capture();
            self.config.tracks[index].keys.remove(i);
        }
        if let Some((a, b)) = swap {
            self.cancel_capture();
            self.config.tracks[index].keys.swap(a, b);
        }
        if let Some(i) = arm {
            if self
                .capture
                .is_some_and(|(t, index, _)| t == track_id && index == i)
            {
                self.cancel_capture();
            } else {
                self.capture = Some((track_id, i, self.now() + 0.15));
                self.input.capture.store(true, Ordering::Relaxed);
            }
        }
        if ui
            .add_enabled(
                len < 64,
                egui::Button::new("+ 添加按键").min_size(vec2(ui.available_width(), 38.0)),
            )
            .clicked()
        {
            self.config.tracks[index].keys.push(Binding::default());
        }
        ui.add_space(10.0);
        muted(
            ui,
            "录入时按 Esc 取消，10 秒后自动结束。Ctrl / Shift / Alt 合并左右两侧；计数按物理按下计算，长按重复消息不重复计数。",
        );
    }
}

impl KeyloomApp {
    fn style_page(&mut self, ui: &mut Ui) {
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("颜色即个性").strong());
                ui.add_space(12.0);
                for (name, color) in [
                    ("薄荷", [85, 222, 195]),
                    ("紫电", [165, 144, 255]),
                    ("暖白", [240, 221, 182]),
                    ("珊瑚", [255, 147, 150]),
                ] {
                    if ui
                        .button(
                            RichText::new(format!("● {name}"))
                                .color(Color32::from_rgb(color[0], color[1], color[2])),
                        )
                        .clicked()
                    {
                        for track in &mut self.config.tracks {
                            for key in &mut track.keys {
                                key.color = color;
                            }
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("恢复默认外观").clicked() {
                        self.config.appearance = Appearance::default();
                    }
                });
            });
            ui.add_space(10.0);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::hover());
            render::grid(
                ui.painter(),
                rect,
                self.config.output.canvas_width,
                self.config.output.canvas_height,
                true,
            );
            render::paint(ui.painter(), rect, &self.scene(), true);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.demo, "演示动效");
                muted(ui, "演示仅影响预览，真实输出与统计继续使用实际输入。");
            });
        });
        ui.add_space(14.0);
        ui.columns(2, |columns| {
            card().show(&mut columns[0], |ui| {
                ui.label(RichText::new("键帽与拖影").size(16.0).strong()); ui.add_space(12.0);
                let a = &mut self.config.appearance;
                style_slider(ui, "整体缩放", &mut a.scale, 0.4..=3.0, "×");
                style_slider(ui, "键帽大小", &mut a.key_size, 28.0..=96.0, " px");
                style_slider(ui, "按键间距", &mut a.gap, 0.0..=32.0, " px");
                style_slider(ui, "圆角半径", &mut a.radius, 0.0..=30.0, " px");
                style_slider(ui, "背景不透明度", &mut a.opacity, 0.1..=1.0, "");
                style_slider(ui, "拖影长度", &mut a.trail_length, 0.0..=600.0, " px");
                style_slider(ui, "拖影速度", &mut a.trail_speed, 60.0..=800.0, " px/s");
                ui.add_space(8.0); ui.checkbox(&mut a.show_counts, "显示按下次数"); ui.checkbox(&mut a.show_kps, "显示每秒按键数");
            });
            card().show(&mut columns[1], |ui| {
                ui.label(RichText::new("出现、停留与离开").size(16.0).strong()); ui.add_space(12.0);
                let a = &mut self.config.appearance;
                ui.checkbox(&mut a.animations, "平滑按压、显隐与补位动画");
                ui.add_space(8.0); ui.separator(); ui.add_space(8.0);
                ui.checkbox(&mut a.auto_hide, "空闲时自动隐藏按键");
                ui.add_enabled_ui(a.auto_hide, |ui| {
                    ui.label(RichText::new("松开后保留").color(MUTED).size(12.0));
                    ui.add(egui::Slider::new(&mut a.idle_seconds, 0.5..=120.0).logarithmic(true).suffix(" 秒"));
                    ui.add_space(10.0); ui.checkbox(&mut a.compact, "隐藏后让其他按键平滑补位");
                    ui.add_enabled_ui(a.compact, |ui| {
                        egui::ComboBox::from_id_salt("compact-align").selected_text(match a.compact_align { CompactAlign::Start => "向起点靠拢", CompactAlign::Center => "向中心靠拢", CompactAlign::End => "向终点靠拢" }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut a.compact_align, CompactAlign::Start, "向起点靠拢");
                            ui.selectable_value(&mut a.compact_align, CompactAlign::Center, "向中心靠拢");
                            ui.selectable_value(&mut a.compact_align, CompactAlign::End, "向终点靠拢");
                        });
                    });
                    ui.add_space(8.0); ui.checkbox(&mut a.session_count, "重新出现时从零显示会话次数");
                });
                ui.add_space(16.0); muted(ui, "长按中的键始终可见。每个按键的出现 / 消失方向在「轨道与按键」中单独设置。");
                ui.add_space(8.0); muted(ui, "会话次数只影响显示；累计统计始终保留。工作台关闭「实时预览」后会显示所有隐藏键，方便编辑。");
            });
        });
    }
    fn stream_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                status_dot(ui, self.config.output.obs, LILAC);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if self.config.output.obs {
                            "原生输出已开启"
                        } else {
                            "准备好，将按键带入直播"
                        })
                        .size(19.0)
                        .strong(),
                    );
                    muted(
                        ui,
                        "桌面覆盖和直播输出独立控制。关闭设置窗口后，输出继续工作。",
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if accent_button(
                        ui,
                        if self.config.output.obs {
                            "停止 OBS 输出"
                        } else {
                            "开启 OBS 输出"
                        },
                    )
                    .clicked()
                    {
                        self.config.output.obs = !self.config.output.obs;
                    }
                });
            });
            ui.add_space(16.0);
            ui.separator();
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("画布");
                let o = &mut self.config.output;
                egui::ComboBox::from_id_salt("resolution")
                    .selected_text(format!("{} × {}", o.canvas_width, o.canvas_height))
                    .width(166.0)
                    .show_ui(ui, |ui| {
                        for (name, w, h) in [
                            ("1080p · 16:9", 1920, 1080),
                            ("1440p · 16:9", 2560, 1440),
                            ("4K · 16:9", 3840, 2160),
                            ("超宽 · 21:9", 2560, 1080),
                            ("竖屏 · 9:16", 1080, 1920),
                        ] {
                            if ui
                                .selectable_label(o.canvas_width == w && o.canvas_height == h, name)
                                .clicked()
                            {
                                o.canvas_width = w;
                                o.canvas_height = h;
                            }
                        }
                    });
                if ui
                    .add_enabled(o.obs, egui::Button::new("查看输出窗口"))
                    .clicked()
                {
                    ctx.send_viewport_cmd_to(obs_id(), ViewportCommand::Focus);
                }
                if ui.button("复制窗口标题").clicked() {
                    ctx.copy_text(obs::WINDOW_TITLE.into());
                    self.notify("已复制 OBS 原生输出窗口标题");
                }
            });
            let frame_rate = if self.config.output.unlimited_fps {
                "无限制".to_string()
            } else {
                format!("{} FPS", self.frame_limit())
            };
            muted(
                ui,
                &format!("输出帧率：{frame_rate} · 在「偏好设置 → 渲染帧率」中调整"),
            );
        });
        ui.add_space(14.0);
        ui.columns(2, |columns| {
            card().show(&mut columns[0], |ui| {
                ui.label(RichText::new("01   连接 OBS").size(17.0).strong());
                ui.add_space(10.0);
                muted(ui, "OBS 28+ → 工具 → WebSocket 服务器设置 → 启用服务器。");
                ui.add_space(12.0);
                egui::Grid::new("obs-connection")
                    .num_columns(2)
                    .spacing([10.0, 12.0])
                    .show(ui, |ui| {
                        ui.label("地址");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.config.output.obs_host)
                                .desired_width(180.0),
                        );
                        ui.end_row();
                        ui.label("端口");
                        ui.add(
                            egui::DragValue::new(&mut self.config.output.obs_port).range(1..=65535),
                        );
                        ui.end_row();
                        ui.label("密码");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.obs_password)
                                .password(true)
                                .hint_text("仅保留在内存")
                                .desired_width(180.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(12.0);
                if ui
                    .add_enabled(
                        !self.obs_busy,
                        egui::Button::new(if self.obs_busy {
                            "正在处理…"
                        } else {
                            "验证连接 / 刷新场景"
                        }),
                    )
                    .clicked()
                {
                    self.obs_busy = true;
                    self.obs_status = "正在验证 OBS WebSocket…".into();
                    let _ = self.obs.tx.send(obs::Command::Verify(self.connection()));
                }
                ui.add_space(10.0);
                ui.label(RichText::new(&self.obs_status).size(12.0).color(MUTED));
            });
            card().show(&mut columns[1], |ui| {
                ui.label(RichText::new("02   添加到直播场景").size(17.0).strong());
                ui.add_space(10.0);
                muted(
                    ui,
                    "一键创建原生窗口捕获、配置绿色色度键，并将画面适配到所选画布尺寸。",
                );
                ui.add_space(14.0);
                egui::ComboBox::from_id_salt("obs-scene")
                    .selected_text(if self.config.output.obs_scene.is_empty() {
                        "当前正在输出的场景"
                    } else {
                        &self.config.output.obs_scene
                    })
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.config.output.obs_scene,
                            String::new(),
                            "当前正在输出的场景",
                        );
                        for scene in &self.obs_scenes {
                            ui.selectable_value(
                                &mut self.config.output.obs_scene,
                                scene.clone(),
                                scene,
                            );
                        }
                    });
                ui.add_space(14.0);
                if ui
                    .add_enabled(
                        !self.obs_busy,
                        egui::Button::new("一键添加 / 更新 Keyloom 源")
                            .fill(Color32::from_rgb(53, 44, 79))
                            .min_size(vec2(240.0, 38.0)),
                    )
                    .clicked()
                {
                    self.config.output.obs = true;
                    self.obs_busy = true;
                    self.obs_status = "正在准备原生窗口与捕获源…".into();
                    self.install_at = Some(self.now() + 0.8);
                }
                ui.add_space(12.0);
                muted(
                    ui,
                    "重复添加会更新同名 Keyloom 源。编码、RTMP 推流与录制由 OBS 负责。",
                );
            });
        });
        ui.add_space(14.0);
        card().show(ui, |ui| {
            ui.label(RichText::new("手动接入也很简单").strong()); ui.add_space(8.0);
            muted(ui, "1. 开启上方 OBS 输出，在 OBS 添加「窗口捕获」，选择 Keyloom OBS Output。");
            muted(ui, "2. 捕获方式选择 Windows 10（1903 及以上），关闭「捕获光标」，启用「客户区」。");
            muted(ui, "3. 添加「色度键」滤镜，选择绿色；推荐相似度 80、平滑度 20、溢色减少 30。");
            ui.add_space(10.0);
            ui.label(RichText::new("输出窗口可放在设置窗口后面，需保持未最小化。绿色背景用于 OBS 去底，色度键的半透明边缘会与桌面原生透明效果略有差异。").size(12.0).color(LILAC));
        });
    }
    fn stats_page(&mut self, ui: &mut Ui) {
        ui.columns(3, |columns| {
            let data = [
                ("累计按下", self.engine.stats.total.to_string(), MINT),
                (
                    "当前速度",
                    format!("{} /s", self.engine.recent.len()),
                    LILAC,
                ),
                ("已记录按键", self.engine.stats.keys.len().to_string(), TEXT),
            ];
            for (column, (title, value, color)) in columns.iter_mut().zip(data) {
                card().show(column, |ui| {
                    muted(ui, title);
                    ui.label(RichText::new(value).size(32.0).strong().color(color));
                });
            }
        });
        ui.add_space(18.0);
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("按键分布").size(17.0).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("清空统计").clicked() {
                        self.reset_stats = true;
                    }
                    if ui.button("导出统计").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name("keyloom-stats.json")
                            .add_filter("JSON", &["json"])
                            .save_file()
                    {
                        match storage::write_json(&path, &self.engine.stats) {
                            Ok(()) => self.notify("统计已导出"),
                            Err(e) => self.notify(format!("导出失败：{e}")),
                        }
                    }
                });
            });
            ui.add_space(16.0);
            let mut entries: Vec<_> = self.engine.stats.keys.iter().collect();
            entries.sort_by_key(|a| std::cmp::Reverse(a.1.count));
            if entries.is_empty() {
                ui.add_space(30.0);
                muted(ui, "还没有记录。按一下已配置的按键，即可看到统计。");
                ui.add_space(30.0);
            } else {
                let max = entries[0].1.count.max(1) as f32;
                egui::Grid::new("stats-table")
                    .striped(true)
                    .spacing([24.0, 14.0])
                    .min_col_width(60.0)
                    .show(ui, |ui| {
                        for heading in ["按键", "次数 / 分布", "峰值 KPS", "活跃平均 KPS"]
                        {
                            muted(ui, heading);
                        }
                        ui.end_row();
                        for (key, stats) in entries {
                            ui.label(RichText::new(key).strong().color(MINT));
                            ui.add(
                                egui::ProgressBar::new(stats.count as f32 / max)
                                    .desired_width(230.0)
                                    .fill(MINT.gamma_multiply(0.6))
                                    .text(stats.count.to_string()),
                            );
                            ui.label(stats.peak.to_string());
                            ui.label(format!(
                                "{:.2}",
                                if stats.active > 0.0 {
                                    stats.count as f64 / stats.active
                                } else {
                                    stats.count as f64
                                }
                            ));
                            ui.end_row();
                        }
                    });
            }
        });
        ui.add_space(12.0);
        muted(
            ui,
            "只统计已配置的按键，不保存输入文本。相同按键绑定多个轨道仍只计一次；活跃平均值采用相邻按下间隔（最长按 2 秒计算），与旧版口径一致。",
        );
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        card().show(ui, |ui| {
            ui.label(RichText::new("窗口与常驻").size(17.0).strong()); ui.add_space(12.0);
            ui.add_enabled_ui(self.tray.is_some(), |ui| { ui.checkbox(&mut self.config.output.close_to_tray, "关闭主窗口时隐藏到托盘"); ui.checkbox(&mut self.config.output.start_hidden, "下次启动时直接进入托盘"); });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.label("桌面覆盖显示器");
                self.config.output.monitor = self.config.output.monitor.min(self.monitors.len().saturating_sub(1));
                egui::ComboBox::from_id_salt("monitor").selected_text(format!("显示器 {}", self.config.output.monitor + 1)).width(245.0).show_ui(ui, |ui| {
                    for (index, monitor) in self.monitors.iter().enumerate() {
                        ui.selectable_value(&mut self.config.output.monitor, index, format!("{}  {} × {}  ({}%) · {} Hz", monitor.name, (monitor.width * monitor.scale) as u32, (monitor.height * monitor.scale) as u32, (monitor.scale * 100.0) as u32, monitor.refresh_hz));
                    }
                });
                if ui.button("刷新显示器").clicked() { self.monitors = input::monitors(); self.notify("显示器列表已更新"); }
            });
            ui.add_space(12.0); muted(ui, "桌面覆盖置顶、透明、鼠标穿透。支持多显示器与不同 DPI；独占全屏游戏请使用无边框窗口模式。");
        });
        ui.add_space(14.0);
        card().show(ui, |ui| {
            ui.label(RichText::new("渲染帧率").size(17.0).strong());
            ui.add_space(10.0);
            let refresh = self.refresh_hz();
            let desktop_fps = self.desktop_frames.fps();
            let output = &mut self.config.output;
            output.fps = output.fps.clamp(1, refresh);
            ui.horizontal_wrapped(|ui| {
                ui.label("输出帧率");
                ui.add_enabled(!output.unlimited_fps,
                    egui::Slider::new(&mut output.fps, 1..=refresh).suffix(" FPS").integer());
                ui.checkbox(&mut output.unlimited_fps, "无限制");
                if ui.button("恢复默认 60 FPS").clicked() {
                    output.fps = 60.min(refresh);
                    output.unlimited_fps = false;
                }
            });
            ui.add_space(6.0);
            muted(ui, &format!("显示器 {} · 当前刷新率 {} Hz · 滑块上限 {} FPS", output.monitor + 1, refresh, refresh));
            if output.desktop { muted(ui, &format!("桌面覆盖实际绘制：{desktop_fps:.1} FPS")); }
            muted(ui, "桌面覆盖与 OBS 共用此帧率，隐藏主窗口后继续生效。无限制按 GPU 能力绘制，功耗会增加；屏幕可见刷新仍受显示器限制。");
        });
        ui.add_space(14.0);
        ui.columns(2, |columns| {
            card().show(&mut columns[0], |ui| {
                ui.label(RichText::new("全局输入").size(17.0).strong());
                ui.add_space(12.0);
                let mut active = !self.engine.paused;
                if ui
                    .checkbox(&mut active, "监听已配置的键盘 / 鼠标按键")
                    .changed()
                {
                    self.engine.release_all(self.now());
                    self.engine.paused = !active;
                }
                ui.add_space(6.0);
                muted(ui, &self.input_status);
                for warning in &self.input_warnings {
                    muted(ui, warning);
                }
                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);
                for (keys, name) in [
                    ("Ctrl + Alt + K", "开关桌面覆盖"),
                    ("Ctrl + Alt + O", "开关 OBS 输出"),
                    ("Ctrl + Alt + M", "打开主窗口"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(keys).monospace().color(MINT));
                        muted(ui, name);
                    });
                }
            });
            card().show(&mut columns[1], |ui| {
                ui.label(RichText::new("配置与迁移").size(17.0).strong());
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("导入布局").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Keyloom / 旧版 JSON", &["json"])
                            .pick_file()
                    {
                        match storage::import_config(&path) {
                            Ok(mut c) => {
                                c.output = self.config.output.clone();
                                self.config = c;
                                self.cancel_capture();
                                self.notify(
                                    "布局已导入，可通过撤销恢复。当前输出开关与连接设置保留。",
                                );
                            }
                            Err(e) => self.notify(format!("导入失败：{e}")),
                        }
                    }
                    if ui.button("导出布局").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .set_file_name("keyloom-layout.json")
                            .add_filter("JSON", &["json"])
                            .save_file()
                    {
                        match storage::write_json(&path, &self.config) {
                            Ok(()) => self.notify("布局已导出"),
                            Err(e) => self.notify(format!("导出失败：{e}")),
                        }
                    }
                });
                ui.add_space(8.0);
                if ui.button("打开数据文件夹").clicked() {
                    match std::fs::create_dir_all(&self.paths.dir).and_then(|_| {
                        std::process::Command::new("explorer.exe")
                            .arg(&self.paths.dir)
                            .spawn()
                            .map(|_| ())
                    }) {
                        Ok(()) => {}
                        Err(e) => self.notify(format!("无法打开文件夹：{e}")),
                    }
                }
                ui.add_space(8.0);
                muted(ui, &self.paths.dir.display().to_string());
                ui.add_space(8.0);
                muted(
                    ui,
                    "编辑实时生效，自动保存并保留上一份有效备份。支持导入旧版 config.json。",
                );
            });
        });
        ui.add_space(14.0);
        card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&self.icon).fit_to_exact_size(vec2(48.0, 48.0)));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(concat!("Keyloom 键流  ", env!("CARGO_PKG_VERSION")))
                            .strong()
                            .size(18.0),
                    );
                    muted(ui, "Rust · egui · OpenGL · Win32    /    MIT License");
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("保存并退出").clicked() {
                        self.quitting = true;
                        self.save_now();
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });
            ui.add_space(8.0);
            muted(ui, &format!("当前渲染设备：{}", self.gpu));
        });
    }
    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(id) = self.delete_track {
            egui::Window::new("删除轨道")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("删除此轨道及其按键绑定？累计统计会保留，删除后可撤销。");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            self.delete_track = None;
                        }
                        if ui
                            .button(
                                RichText::new("删除轨道").color(Color32::from_rgb(255, 149, 155)),
                            )
                            .clicked()
                        {
                            self.cancel_capture();
                            self.config.tracks.retain(|t| t.id != id);
                            self.delete_track = None;
                            self.notify("轨道已删除，可通过撤销恢复。");
                        }
                    });
                });
        }
        if self.reset_stats {
            egui::Window::new("清空累计统计")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("清空所有按键次数、峰值与会话记录？此操作无法撤销。");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("保留统计").clicked() {
                            self.reset_stats = false;
                        }
                        if ui
                            .button(
                                RichText::new("清空统计").color(Color32::from_rgb(255, 149, 155)),
                            )
                            .clicked()
                        {
                            self.engine.reset();
                            self.reset_stats = false;
                            self.save_now();
                            self.notify("累计统计已清空");
                        }
                    });
                });
        }
    }
    fn output_windows(&self, ctx: &egui::Context) {
        let smoke = self.smoke;
        let unlimited = self.config.output.unlimited_fps;
        let owner = self.owner.clone();
        let output = &self.config.output;
        let actual = Scene {
            config: self.config.clone(),
            keys: self.engine.keys.clone(),
            stats: self.engine.stats.clone(),
            now: self.now(),
        };
        let scene = Arc::new(if self.smoke { self.scene() } else { actual });
        if output.desktop {
            let owner = owner.clone();
            let monitor = &self.monitors[output.monitor.min(self.monitors.len() - 1)];
            let desktop_scene = scene.clone();
            let frames = self.desktop_frames.clone();
            ctx.show_viewport_deferred(
                desktop_id(),
                egui::ViewportBuilder::default()
                    .with_title("Keyloom Desktop Overlay")
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_mouse_passthrough(true)
                    .with_taskbar(false)
                    .with_active(false)
                    .with_resizable(false)
                    .with_window_level(egui::WindowLevel::AlwaysOnTop)
                    .with_position([monitor.x, monitor.y])
                    .with_inner_size([monitor.width, monitor.height]),
                move |ctx, _| {
                    if let Err(error) = native::ensure_desktop()
                        && let Some(owner) = owner.upgrade()
                    {
                        owner.lock().unwrap().notify(error);
                    }
                    let desktop_scene = current_scene(&owner, &desktop_scene);
                    egui::CentralPanel::default()
                        .frame(Frame::new().fill(Color32::TRANSPARENT))
                        .show(ctx, |ui| {
                            render::paint(ui.painter(), ui.max_rect(), &desktop_scene, false);
                            frames.paint(ui);
                        });
                    if unlimited {
                        ctx.request_repaint();
                    }
                    if smoke {
                        smoke_capture(ctx, "desktop", desktop_scene.now);
                    }
                },
            );
            fit_native_window("Keyloom Desktop Overlay", monitor, true, None);
        }
        if output.obs {
            let monitor = &self.monitors[0];
            let obs_scene = scene;
            let frames = self.obs_frames.clone();
            ctx.show_viewport_deferred(
                obs_id(),
                egui::ViewportBuilder::default()
                    .with_title(obs::WINDOW_TITLE)
                    .with_decorations(false)
                    .with_transparent(false)
                    .with_mouse_passthrough(true)
                    .with_taskbar(true)
                    .with_active(false)
                    .with_resizable(false)
                    .with_inner_size([
                        output.canvas_width as f32 / monitor.scale,
                        output.canvas_height as f32 / monitor.scale,
                    ])
                    .with_position([monitor.x + 24.0, monitor.y + 24.0]),
                move |ctx, _| {
                    let _ = native::ensure_frame_limit(obs::WINDOW_TITLE);
                    if ctx.input(|i| i.viewport().close_requested()) {
                        if let Some(owner) = owner.upgrade() {
                            owner.lock().unwrap().config.output.obs = false;
                        }
                        input::wake(ctx);
                    }
                    let obs_scene = current_scene(&owner, &obs_scene);
                    egui::CentralPanel::default()
                        .frame(Frame::new().fill(render::CHROMA))
                        .show(ctx, |ui| {
                            render::paint(ui.painter(), ui.max_rect(), &obs_scene, false);
                            frames.paint(ui);
                        });
                    if unlimited {
                        ctx.request_repaint();
                    }
                    if smoke {
                        smoke_capture(ctx, "obs", obs_scene.now);
                    }
                },
            );
            fit_native_window(
                obs::WINDOW_TITLE,
                monitor,
                false,
                Some((output.canvas_width, output.canvas_height)),
            );
        }
    }
}

impl KeyloomApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.hidden && input::main_is_visible() {
            self.hidden = false;
        }
        self.poll(ctx);
        let now = self.now();
        if self.initial_visibility && now > 0.25 {
            self.initial_visibility = false;
            if self.config.output.start_hidden && !self.smoke {
                self.hide(ctx);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.config.output.close_to_tray && self.tray.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide(ctx);
            } else {
                self.quitting = true;
                self.save_now();
            }
        }
        if !ctx.wants_keyboard_input() {
            if ctx.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::CTRL,
                    egui::Key::Z,
                ))
            }) {
                self.undo();
            }
            if ctx.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ))
            }) {
                self.redo();
            }
        }
        if !self.hidden {
            self.sidebar(ctx);
            egui::TopBottomPanel::bottom("status")
                .frame(Frame::new().fill(BG).inner_margin(Margin::symmetric(22, 8)))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, !self.engine.paused, MINT);
                        ui.label(
                            RichText::new(if self.engine.paused {
                                "输入已暂停"
                            } else {
                                "全局输入"
                            })
                            .size(11.0)
                            .color(MUTED),
                        );
                        ui.separator();
                        ui.label(RichText::new(&self.gpu).size(10.0).color(MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("原生绘制 / 无浏览器运行时")
                                    .size(10.0)
                                    .color(MUTED),
                            );
                        });
                    });
                });
            egui::CentralPanel::default()
                .frame(Frame::new().fill(BG).inner_margin(24))
                .show(ctx, |ui| {
                    self.header(ui);
                    egui::ScrollArea::vertical()
                        .id_salt(("page-scroll", self.page as u8))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let alpha = if self.config.appearance.animations {
                                ctx.animate_bool_with_time(
                                    egui::Id::new("page-transition"),
                                    true,
                                    0.18,
                                )
                            } else {
                                1.0
                            };
                            ui.set_opacity(alpha);
                            match self.page {
                                Page::Layout => self.layout_page(ui, ctx),
                                Page::Tracks => self.tracks_page(ui),
                                Page::Style => self.style_page(ui),
                                Page::Stream => self.stream_page(ui, ctx),
                                Page::Stats => self.stats_page(ui),
                                Page::Settings => self.settings_page(ui),
                            }
                            ui.add_space(20.0);
                        });
                });
            self.dialogs(ctx);
            if self.capture.is_some() {
                egui::Area::new(egui::Id::new("capture-banner"))
                    .anchor(Align2::CENTER_BOTTOM, [80.0, -46.0])
                    .order(egui::Order::Tooltip)
                    .show(ctx, |ui| {
                        Frame::new()
                            .fill(Color32::from_rgb(52, 44, 78))
                            .corner_radius(10)
                            .inner_margin(14)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("请按下要绑定的键盘按键或鼠标按钮");
                                    if ui.button("取消 (Esc)").clicked() {
                                        self.cancel_capture();
                                    }
                                });
                            });
                    });
            } else if now < self.toast_until && !self.toast.is_empty() {
                egui::Area::new(egui::Id::new("toast"))
                    .anchor(Align2::CENTER_BOTTOM, [80.0, -46.0])
                    .order(egui::Order::Tooltip)
                    .show(ctx, |ui| {
                        Frame::new()
                            .fill(Color32::from_rgb(34, 63, 59))
                            .stroke(Stroke::new(1.0_f32, MINT.gamma_multiply(0.4)))
                            .corner_radius(10)
                            .inner_margin(14)
                            .show(ui, |ui| {
                                ui.set_max_width(680.0);
                                ui.label(&self.toast);
                            });
                    });
            }
        }
        self.sync_edits();
        self.output_windows(ctx);
        self.service_window(ctx);
        let active = self.engine.animated(now, &self.config) || (self.demo && !self.hidden);
        let limit = self.frame_limit();
        if active && limit == 0 {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(
                Duration::from_secs_f64(if active {
                    1.0 / limit.max(1) as f64
                } else {
                    1.0
                }) + Duration::from_secs_f32(ctx.input(|i| i.predicted_dt)),
            );
        }
        if self.smoke {
            if now > 2.6 && self.smoke_stage == 0 {
                self.smoke_stage = 1;
                self.hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
            if now > 3.3 && self.smoke_stage == 1 {
                self.smoke_stage = 2;
                self.show(ctx);
            }
            if now > 0.7 && !self.screenshot_requested {
                self.screenshot_requested = true;
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            let screenshot = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(image) = screenshot {
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("artifacts");
                let _ = std::fs::create_dir_all(&dir);
                let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                let path = dir.join(format!("page-{}.png", self.page as u8));
                let _ = image::save_buffer(
                    path,
                    &pixels,
                    image.width() as u32,
                    image.height() as u32,
                    image::ColorType::Rgba8,
                );
            }
            if now > 4.0 {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("artifacts")
                    .join(format!("runtime-{}.json", self.page as u8));
                let report = serde_json::json!({"gpu":self.gpu,"tray_registered":self.tray.is_some(),"input":self.input_status,"hotkey_warnings":self.input_warnings,"hidden_window_restored":self.smoke_stage==2});
                let _ = std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap());
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

/// All callbacks run on eframe's UI thread. Shared ownership lets the service
/// viewport update the app while Win32 suppresses redraws of the hidden root.
pub struct Host {
    app: Arc<Mutex<KeyloomApp>>,
    _driver: input::RepaintDriver,
}
impl Host {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let app = Arc::new(Mutex::new(KeyloomApp::new(cc)));
        app.lock().unwrap().owner = Arc::downgrade(&app);
        let driver = input::RepaintDriver::start();
        app.lock().unwrap().render_rate = driver.fps.clone();
        Self {
            app,
            _driver: driver,
        }
    }
}
impl eframe::App for Host {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let mut app = self.app.lock().unwrap();
        app.update(ctx, frame);
        app.sync_frame_clock();
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        let mut app = self.app.lock().unwrap();
        app.save_now();
        if let Some(path) = std::env::var_os("KEYLOOM_FRAME_REPORT") {
            let report = serde_json::json!({
                "limit":app.frame_limit(), "refresh_hz":app.refresh_hz(),
                "unlimited":app.config.output.unlimited_fps,
                "desktop":app.desktop_frames.trace(), "obs":app.obs_frames.trace(),
            });
            let _ = std::fs::write(path, serde_json::to_vec(&report).unwrap());
        }
    }
}

impl KeyloomApp {
    fn service_window(&self, ctx: &egui::Context) {
        let owner = self.owner.clone();
        ctx.show_viewport_deferred(
            input::service_id(),
            egui::ViewportBuilder::default()
                .with_title("Keyloom Background Service")
                .with_decorations(false)
                .with_transparent(true)
                .with_mouse_passthrough(true)
                .with_taskbar(false)
                .with_active(false)
                .with_resizable(false)
                .with_inner_size([1.0, 1.0])
                .with_position([0.0, 0.0]),
            move |ctx, _| {
                let _ = native::ensure_alpha("Keyloom Background Service");
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(Color32::TRANSPARENT))
                    .show(ctx, |_| {});
                if let Some(owner) = owner.upgrade() {
                    let mut app = owner.lock().unwrap();
                    if app.hidden || !input::main_is_visible() {
                        app.poll(ctx);
                        app.sync_edits();
                        app.output_windows(ctx);
                        if app.smoke && app.smoke_stage == 1 && app.now() > 3.3 {
                            app.smoke_stage = 2;
                            app.show(ctx);
                        }
                    }
                    app.sync_frame_clock();
                }
            },
        );
    }
}

fn current_scene(owner: &Weak<Mutex<KeyloomApp>>, fallback: &Scene) -> Scene {
    if let Some(owner) = owner.upgrade() {
        let app = owner.lock().unwrap();
        if app.smoke {
            app.scene()
        } else {
            Scene {
                config: app.config.clone(),
                keys: app.engine.keys.clone(),
                stats: app.engine.stats.clone(),
                now: app.now(),
            }
        }
    } else {
        fallback.clone()
    }
}

fn desktop_id() -> ViewportId {
    ViewportId::from_hash_of("desktop-native")
}
fn obs_id() -> ViewportId {
    ViewportId::from_hash_of("obs-native")
}
fn style_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    ui.label(RichText::new(label).size(12.0).color(MUTED));
    ui.add(egui::Slider::new(value, range).suffix(suffix));
    ui.add_space(3.0);
}
fn fit_native_window(
    title: &str,
    monitor: &input::Monitor,
    desktop: bool,
    size: Option<(u32, u32)>,
) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let title: Vec<u16> = format!("{title}\0").encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let mut r = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return;
        }
        let (width, height) = size.unwrap_or((
            (monitor.width * monitor.scale).round() as u32,
            (monitor.height * monitor.scale).round() as u32,
        ));
        let x = (monitor.x * monitor.scale).round() as i32 + if desktop { 0 } else { 24 };
        let y = (monitor.y * monitor.scale).round() as i32 + if desktop { 0 } else { 24 };
        if r.left != x
            || r.top != y
            || r.right - r.left != width as i32
            || r.bottom - r.top != height as i32
        {
            SetWindowPos(
                hwnd,
                if desktop {
                    HWND_TOPMOST
                } else {
                    std::ptr::null_mut()
                },
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | if desktop { 0 } else { SWP_NOZORDER },
            );
        }
    }
}

fn smoke_capture(ctx: &egui::Context, name: &str, now: f64) {
    let id = egui::Id::new(("smoke-output", name));
    if now > 2.0 && !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(id, true));
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
    }
    let screenshot = ctx.input(|i| {
        i.events.iter().find_map(|event| {
            if let egui::Event::Screenshot { image, .. } = event {
                Some(image.clone())
            } else {
                None
            }
        })
    });
    if let Some(image) = screenshot {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("artifacts");
        let _ = std::fs::create_dir_all(&dir);
        let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
        let _ = image::save_buffer(
            dir.join(format!("{name}.png")),
            &pixels,
            image.width() as u32,
            image.height() as u32,
            image::ColorType::Rgba8,
        );
    }
}

fn card() -> Frame {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(10)
        .inner_margin(14)
}
fn muted(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(MUTED));
}
fn accent_button(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(text)
                .color(Color32::from_rgb(12, 31, 28))
                .strong(),
        )
        .fill(MINT)
        .min_size(vec2(104.0, 32.0)),
    )
}
fn status_dot(ui: &mut Ui, on: bool, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(
        r.center(),
        3.0,
        if on {
            color
        } else {
            Color32::from_rgb(64, 77, 90)
        },
    );
}
fn coordinate(ui: &mut Ui, label: &str, value: &mut f32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).color(MUTED));
        ui.add(
            egui::DragValue::new(value)
                .range(0.0..=100.0)
                .speed(0.1)
                .suffix(" %")
                .fixed_decimals(1),
        );
    });
}
fn direction_combo(ui: &mut Ui, value: &mut Direction, id: &str) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(format!("拖影{}", value.label()))
        .width(108.0)
        .show_ui(ui, |ui| {
            for dir in Direction::ALL {
                ui.selectable_value(value, dir, format!("拖影{}", dir.label()));
            }
        });
}
fn motion_combo(ui: &mut Ui, value: &mut Motion, id: &str) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label())
        .width(96.0)
        .show_ui(ui, |ui| {
            for motion in Motion::ALL {
                ui.selectable_value(value, motion, motion.label());
            }
        });
}
fn all_keys() -> Vec<String> {
    let mut keys: Vec<_> = ('A'..='Z')
        .chain('0'..='9')
        .map(|c| c.to_string())
        .collect();
    keys.extend(
        [
            "SPACE",
            "CTRL",
            "SHIFT",
            "ALT",
            "WIN",
            "TAB",
            "ENTER",
            "BACKSPACE",
            "ESC",
            "CAPSLOCK",
            "UP",
            "DOWN",
            "LEFT",
            "RIGHT",
            "HOME",
            "END",
            "PAGEUP",
            "PAGEDOWN",
            "INS",
            "DEL",
            "PRINTSCREEN",
            "PAUSE",
            "NUMLOCK",
            "SCROLLLOCK",
            "LMB",
            "RMB",
            "MMB",
            "X1",
            "X2",
            ";",
            "=",
            ",",
            "-",
            ".",
            "/",
            "`",
            "[",
            "\\",
            "]",
            "'",
            "NUM*",
            "NUM+",
            "NUM-",
            "NUM.",
            "NUM/",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    keys.extend((1..=24).map(|i| format!("F{i}")));
    keys.extend((0..=9).map(|i| format!("NUM{i}")));
    keys
}
fn nav_icon(p: &egui::Painter, c: egui::Pos2, index: usize, color: Color32) {
    let s = Stroke::new(1.4_f32, color);
    match index {
        0 => {
            for x in [-5.0, 4.0] {
                for y in [-5.0, 4.0] {
                    p.rect_stroke(
                        Rect::from_center_size(c + vec2(x, y), vec2(6.0, 6.0)),
                        1,
                        s,
                        StrokeKind::Inside,
                    );
                }
            }
        }
        1 => {
            for y in [-6.0, 0.0, 6.0] {
                p.circle_stroke(c + vec2(-6.0, y), 1.4, s);
                p.line_segment([c + vec2(-1.0, y), c + vec2(8.0, y)], s);
            }
        }
        2 => {
            p.circle_stroke(c, 8.0, s);
            p.circle_filled(c + vec2(-3.0, -2.0), 1.5, color);
            p.circle_filled(c + vec2(3.0, -3.0), 1.5, color);
            p.circle_filled(c + vec2(3.0, 3.0), 1.5, color);
        }
        3 => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(17.0, 12.0)),
                3,
                s,
                StrokeKind::Inside,
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(-2.0, -3.0),
                    c + vec2(-2.0, 3.0),
                    c + vec2(3.0, 0.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        4 => {
            for (x, h) in [(-6.0, 6.0), (0.0, 14.0), (6.0, 10.0)] {
                p.rect_filled(
                    Rect::from_min_size(c + vec2(x - 1.5, 7.0 - h), vec2(3.0, h)),
                    1,
                    color,
                );
            }
        }
        _ => {
            for (y, x) in [(-6.0, -3.0), (0.0, 4.0), (6.0, -1.0)] {
                p.line_segment([c + vec2(-8.0, y), c + vec2(8.0, y)], s);
                p.circle_filled(c + vec2(x, y), 2.5, BG);
                p.circle_stroke(c + vec2(x, y), 2.5, s);
            }
        }
    }
}
fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for path in [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/msyh.ttf",
        "C:/Windows/Fonts/simhei.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "chinese".into(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push("chinese".into());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("chinese".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = BG;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = Color32::from_rgb(34, 86, 77);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, MINT);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 39, 50);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(31, 39, 50);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 57, 68);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(42, 57, 68);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MINT.gamma_multiply(0.6));
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(37, 78, 70);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(37, 78, 70);
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
    ] {
        widget.corner_radius = egui::CornerRadius::same(6);
    }
    style.spacing.button_padding = vec2(11.0, 7.0);
    style.spacing.item_spacing = vec2(8.0, 7.0);
    style.spacing.slider_width = 170.0;
    style.animation_time = 0.15;
    ctx.set_style(style);
}
