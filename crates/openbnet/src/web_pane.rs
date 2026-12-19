// SPDX-License-Identifier: GPL-3.0-or-later
//! An iced widget that shows a [`Pane`] and passes input on to it. From the
//! example of openbnet-pane; what is different here is that it can be
//! switched off below a dialog, and the window's round corner.

use std::collections::HashMap;
use std::sync::Arc;

use iced::advanced::input_method::{self, InputMethod, Purpose};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, clipboard, layout, renderer};
use iced::keyboard::{self, key};
use iced::mouse::{self, Interaction, ScrollDelta};
use iced::widget::shader::{self, Shader};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, wgpu, window};
use openbnet_pane::{Button, Cursor, Damage, Key, Modifiers, Pane, Rect, Scroll};

/// What a page wants of the widget, to be kept beside its pane and
/// given every event.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    cursor: Option<Cursor>,
    caret: Option<Rect>,
}

impl Hints {
    pub fn update(&mut self, event: &openbnet_pane::Event) {
        match event {
            openbnet_pane::Event::Cursor(cursor) => self.cursor = Some(*cursor),
            openbnet_pane::Event::TextInput(caret) => self.caret = *caret,
            _ => {}
        }
    }
}

/// Fills the space it is given, and keeps the page at that size. `active`:
/// it takes input. `radius` is that of its bottom left corner.
pub fn web_pane<'a>(
    pane: &'a Arc<Pane>,
    hints: &'a Hints,
    active: bool,
    radius: f32,
) -> WebPane<'a> {
    let picture = Picture { pane: pane.clone(), radius };
    let picture = Shader::new(picture).width(Length::Fill).height(Length::Fill);
    WebPane { pane, hints, active, picture }
}

pub struct WebPane<'a> {
    pane: &'a Arc<Pane>,
    hints: &'a Hints,
    active: bool,
    picture: Shader<(), Picture>,
}

#[derive(Default)]
struct State {
    /// Key presses go to the page.
    focused: bool,
    /// The window lost the focus while the page had it.
    away: bool,
    /// The pointer is over the page.
    inside: bool,
    /// Buttons pressed on the page and not released yet. Until then the
    /// page gets the pointer even outside of it, for selecting text.
    held: u32,
    modifiers: Modifiers,
}

impl<Message, Theme> Widget<Message, Theme, iced::Renderer> for WebPane<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.picture as &dyn Widget<(), Theme, iced::Renderer>)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.picture as &dyn Widget<(), Theme, iced::Renderer>]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let picture: &dyn Widget<(), Theme, iced::Renderer> = &self.picture;
        picture.draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if !self.active {
            if std::mem::take(&mut state.focused) {
                self.pane.focus(false);
            }
            if std::mem::take(&mut state.inside) {
                self.pane.pointer_left();
            }
            *state = State { modifiers: state.modifiers, ..State::default() };
            return;
        }
        match event {
            Event::Mouse(event) => {
                if self.mouse(state, *event, bounds, cursor, shell.is_event_captured()) {
                    shell.capture_event();
                }
            }
            Event::Keyboard(event) => {
                if let keyboard::Event::ModifiersChanged(modifiers) = event {
                    state.modifiers = modifiers_of(*modifiers);
                }
                if state.focused && !shell.is_event_captured() {
                    self.key(event, clipboard);
                    shell.capture_event();
                }
            }
            Event::InputMethod(event) if state.focused => match event {
                input_method::Event::Preedit(text, selection) => {
                    let caret = selection.as_ref().map_or(text.len(), |range| range.start);
                    self.pane.preedit(text, caret);
                }
                input_method::Event::Commit(text) => self.pane.commit_text(text),
                input_method::Event::Closed => self.pane.preedit("", 0),
                input_method::Event::Opened => {}
            },
            Event::Window(window::Event::Unfocused) if state.focused => {
                (state.focused, state.away) = (false, true);
                self.pane.focus(false);
            }
            Event::Window(window::Event::Focused) if state.away => {
                (state.focused, state.away) = (true, false);
                self.pane.focus(true);
            }
            Event::Window(window::Event::RedrawRequested(_)) if state.focused => {
                if let Some(caret) = self.hints.caret {
                    let at = Vector::new(caret.x as f32, caret.y as f32);
                    let size = Size::new(caret.width as f32, caret.height as f32);
                    shell.request_input_method(&InputMethod::Enabled::<&str> {
                        cursor: Rectangle::new(bounds.position() + at, size),
                        purpose: Purpose::Normal,
                        // The page shows it itself.
                        preedit: None,
                    });
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> Interaction {
        if !self.active {
            return Interaction::None;
        }
        let held = tree.state.downcast_ref::<State>().held > 0;
        if held || cursor.is_over(layout.bounds()) {
            self.hints.cursor.map_or(Interaction::None, interaction_of)
        } else {
            Interaction::None
        }
    }
}

impl WebPane<'_> {
    /// Whether the event was the page's.
    fn mouse(
        &self,
        state: &mut State,
        event: mouse::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        taken: bool,
    ) -> bool {
        let within = |point: Point| {
            (f64::from(point.x - bounds.x), f64::from(point.y - bounds.y))
        };
        let over = cursor.position_over(bounds).filter(|_| !taken);
        match event {
            mouse::Event::CursorMoved { .. } => {
                let at = if state.held > 0 { cursor.position() } else { over };
                if let Some(point) = at {
                    let (x, y) = within(point);
                    state.inside = true;
                    self.pane.pointer_moved(x, y, state.modifiers);
                } else if std::mem::take(&mut state.inside) {
                    self.pane.pointer_left();
                }
                // Others may want to know that the pointer left them.
                false
            }
            mouse::Event::CursorLeft => {
                if std::mem::take(&mut state.inside) {
                    self.pane.pointer_left();
                }
                false
            }
            mouse::Event::ButtonPressed(button) => {
                let Some(point) = over else {
                    if std::mem::take(&mut state.focused) {
                        self.pane.focus(false);
                    }
                    return false;
                };
                if !std::mem::replace(&mut state.focused, true) {
                    self.pane.focus(true);
                }
                match button {
                    mouse::Button::Back => self.pane.back(),
                    mouse::Button::Forward => self.pane.forward(),
                    button => {
                        if let Some(button) = button_of(button) {
                            state.held += 1;
                            let at = within(point);
                            self.pane.pointer_button(button, true, at, state.modifiers);
                        }
                    }
                }
                true
            }
            mouse::Event::ButtonReleased(button) => {
                let (Some(button), Some(point)) = (button_of(button), cursor.position()) else {
                    return false;
                };
                if state.held == 0 {
                    return false;
                }
                state.held -= 1;
                self.pane.pointer_button(button, false, within(point), state.modifiers);
                true
            }
            mouse::Event::WheelScrolled { delta } => {
                let Some(point) = over else { return false };
                let scroll = match delta {
                    ScrollDelta::Lines { x, y } => Scroll::Lines { x: x.into(), y: y.into() },
                    ScrollDelta::Pixels { x, y } => {
                        Scroll::Pixels { x: x.into(), y: y.into() }
                    }
                };
                self.pane.scroll(scroll, within(point), state.modifiers);
                true
            }
            mouse::Event::CursorEntered => false,
        }
    }

    fn key(&self, event: &keyboard::Event, clipboard: &mut dyn Clipboard) {
        let (pressed, key, physical, modifiers, text) = match event {
            keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                text,
                ..
            } => {
                if shortcut(self.pane, key, *physical_key, *modifiers, clipboard) {
                    return;
                }
                (true, modified_key, physical_key, modifiers, text.as_deref())
            }
            keyboard::Event::KeyReleased { modified_key, physical_key, modifiers, .. } => {
                (false, modified_key, physical_key, modifiers, None)
            }
            keyboard::Event::ModifiersChanged(_) => return,
        };
        let plain = !modifiers.control() && !modifiers.alt() && !modifiers.logo();
        let typed = text.filter(|text| plain && !text.chars().any(char::is_control));
        let code = match physical {
            key::Physical::Code(code) => format!("{code:?}"),
            key::Physical::Unidentified(_) => String::new(),
        };
        // What the key typed counts for more than its name: the two
        // differ after a dead key.
        let name = match (typed, key) {
            (Some(text), _) if text.chars().count() == 1 => text.to_owned(),
            (Some(text), _) if !text.is_empty() => return self.pane.commit_text(text),
            (_, keyboard::Key::Character(text)) => text.to_string(),
            (_, keyboard::Key::Named(named)) => format!("{named:?}"),
            (_, keyboard::Key::Unidentified) => return,
        };
        if let Some(key) = Key::from_names(pressed, &name, &code, modifiers_of(*modifiers)) {
            self.pane.key(key);
        }
    }
}

/// The browser's own shortcuts. Copying and cutting are not among them:
/// the page does those.
fn shortcut(
    pane: &Pane,
    key: &keyboard::Key,
    physical: key::Physical,
    modifiers: keyboard::Modifiers,
    clipboard: &mut dyn Clipboard,
) -> bool {
    use key::Named;
    let only = |wanted| modifiers.difference(keyboard::Modifiers::SHIFT) == wanted;
    let latin = key.to_latin(physical).map(|letter| letter.to_ascii_lowercase());
    let named = |wanted| matches!(key, keyboard::Key::Named(named) if *named == wanted);
    if only(keyboard::Modifiers::CTRL) && latin == Some('v') {
        if let Some(text) = clipboard.read(clipboard::Kind::Standard) {
            pane.paste(&text);
        }
    } else if only(keyboard::Modifiers::CTRL) && latin == Some('r') || named(Named::F5) {
        pane.reload();
    } else if only(keyboard::Modifiers::ALT) && named(Named::ArrowLeft) {
        pane.back();
    } else if only(keyboard::Modifiers::ALT) && named(Named::ArrowRight) {
        pane.forward();
    } else {
        return false;
    }
    true
}

fn modifiers_of(modifiers: keyboard::Modifiers) -> Modifiers {
    Modifiers {
        control: modifiers.control(),
        shift: modifiers.shift(),
        alt: modifiers.alt(),
        logo: modifiers.logo(),
    }
}

fn button_of(button: mouse::Button) -> Option<Button> {
    match button {
        mouse::Button::Left => Some(Button::Left),
        mouse::Button::Middle => Some(Button::Middle),
        mouse::Button::Right => Some(Button::Right),
        _ => None,
    }
}

fn interaction_of(cursor: Cursor) -> Interaction {
    match cursor {
        Cursor::Default => Interaction::Idle,
        Cursor::Hidden => Interaction::Hidden,
        Cursor::Pointer => Interaction::Pointer,
        Cursor::Text | Cursor::VerticalText => Interaction::Text,
        Cursor::Crosshair => Interaction::Crosshair,
        Cursor::Help => Interaction::Help,
        Cursor::Progress => Interaction::Progress,
        Cursor::Wait => Interaction::Wait,
        Cursor::Move => Interaction::Move,
        Cursor::Grab => Interaction::Grab,
        Cursor::Grabbing => Interaction::Grabbing,
        Cursor::NotAllowed => Interaction::NotAllowed,
        Cursor::Copy => Interaction::Copy,
        Cursor::Alias => Interaction::Alias,
        Cursor::Cell => Interaction::Cell,
        Cursor::ZoomIn => Interaction::ZoomIn,
        Cursor::ZoomOut => Interaction::ZoomOut,
        Cursor::ResizeHorizontal => Interaction::ResizingHorizontally,
        Cursor::ResizeVertical => Interaction::ResizingVertically,
        Cursor::ResizeRising => Interaction::ResizingDiagonallyUp,
        Cursor::ResizeFalling => Interaction::ResizingDiagonallyDown,
    }
}

impl<'a, Message: 'a, Theme: 'a> From<WebPane<'a>>
    for Element<'a, Message, Theme, iced::Renderer>
{
    fn from(pane: WebPane<'a>) -> Self {
        Element::new(pane)
    }
}

/// The page's pixels, drawn by a shader from a texture that is kept and
/// only brought up to date where the page changed.
///
/// iced's `image` widget will not do here. A new handle per frame is a
/// new image, and iced uploads images of this size in the background
/// and draws nothing until that is done: the page would flicker.
#[derive(Debug, Clone)]
struct Picture {
    pane: Arc<Pane>,
    radius: f32,
}

impl shader::Program<()> for Picture {
    type State = ();
    type Primitive = Picture;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Picture {
        self.clone()
    }
}

impl shader::Primitive for Picture {
    type Pipeline = Pipeline;

    fn prepare(
        &self,
        pipeline: &mut Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &shader::Viewport,
    ) {
        let scale = viewport.scale_factor();
        // This is the one place that knows the window's true scale.
        // Rounded up, so that the page covers a fraction of a pixel too.
        let size = (bounds.width.ceil() as u32, bounds.height.ceil() as u32);
        let owner = self.pane.process_id();
        let mut shown = pipeline.panes.remove(&owner).unwrap_or_else(|| Shown::new(device));
        shown.unused = 0;
        if shown.asked != Some((size, scale)) {
            shown.asked = Some((size, scale));
            self.pane.resize(size, scale);
        }
        let corner = [(bounds.x * scale).round(), (bounds.y * scale).round()];
        let rounding = [self.radius * scale, (bounds.height * scale).round()];
        let corner = [corner[0], corner[1], rounding[0], rounding[1]];
        let corner: Vec<u8> = corner.iter().flat_map(|value| value.to_ne_bytes()).collect();
        queue.write_buffer(&shown.corner, 0, &corner);
        pipeline.upload(&mut shown, &self.pane, device, queue);
        pipeline.panes.insert(owner, shown);
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let shown = pipeline.panes.get(&self.pane.process_id());
        if let Some(page) = shown.and_then(|shown| shown.page.as_ref()) {
            pass.set_pipeline(&pipeline.render);
            pass.set_bind_group(0, &page.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        true
    }
}

/// Everything on the GPU. iced keeps one per kind of primitive, for all
/// windows.
struct Pipeline {
    render: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    /// By the panes' process IDs.
    panes: HashMap<Option<u32>, Shown>,
}

/// One pane.
struct Shown {
    corner: wgpu::Buffer,
    page: Option<Page>,
    /// The size last set.
    asked: Option<((u32, u32), f32)>,
    /// For how many frames, of any window, it was not drawn.
    unused: u32,
}

/// When a pane gives its texture back. Frames of other windows count too, so
/// not at once.
const UNUSED: u32 = 120;

impl Shown {
    fn new(device: &wgpu::Device) -> Shown {
        let corner = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("web pane"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Shown { corner, page: None, asked: None, unused: 0 }
    }
}

struct Page {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    /// The number of the frame it shows.
    sequence: u32,
}

/// One triangle over the whole viewport, which iced sets to the
/// widget's bounds. Every pixel of the page goes to one of the screen,
/// without filtering, so text stays sharp at fractional scales and the
/// page does not stretch while the window is being resized.
const SHADER: &str = "
    @group(0) @binding(0) var page: texture_2d<f32>;
    @group(0) @binding(1) var<uniform> corner: vec4<f32>;

    @vertex
    fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
        let x = f32(index & 1u) * 4.0 - 1.0;
        let y = f32(index >> 1u) * 4.0 - 1.0;
        return vec4<f32>(x, y, 0.0, 1.0);
    }

    @fragment
    fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
        let at = vec2<i32>(floor(position.xy - corner.xy));
        let size = vec2<i32>(textureDimensions(page));
        if any(at < vec2<i32>(0)) || any(at >= size) {
            discard;
        }
        // The bottom left corner is the window's: `corner.z` is its radius,
        // `corner.w` the height of the widget.
        let centre = vec2<f32>(corner.z, corner.w - corner.z);
        let away = position.xy - corner.xy - centre;
        if away.x < 0.0 && away.y > 0.0 && length(away) > corner.z {
            discard;
        }
        return vec4<f32>(textureLoad(page, at, 0).rgb, 1.0);
    }
";

impl shader::Pipeline for Pipeline {
    fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Pipeline {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("web pane"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("web pane"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("web pane"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("web pane"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        });
        // The same kind as the window's, so that colours pass unchanged.
        let format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        Pipeline { render, layout, format, panes: HashMap::new() }
    }

    /// Called after every frame. A page that is no longer shown gives
    /// its texture back.
    fn trim(&mut self) {
        self.panes.retain(|_, shown| {
            shown.unused += 1;
            shown.unused <= UNUSED
        });
    }
}

impl Pipeline {
    fn upload(
        &self,
        shown: &mut Shown,
        pane: &Pane,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) {
        let Some(frame) = pane.frame() else { return };
        let (width, height) = frame.size();
        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return;
        }
        let fits = |page: &Page| {
            let size = page.texture.size();
            (size.width, size.height) == (width, height)
        };
        if !shown.page.as_ref().is_some_and(fits) {
            shown.page = Some(self.page(device, (width, height), &shown.corner));
        }
        let Some(page) = &mut shown.page else { return };
        let rects = match frame.damage_since(page.sequence) {
            Damage::None => Vec::new(),
            Damage::Full => vec![Rect { x: 0, y: 0, width, height }],
            Damage::Rects(rects) => rects,
        };
        page.sequence = frame.sequence();
        for rect in rects {
            let start = (u64::from(rect.y) * u64::from(width) + u64::from(rect.x)) * 4;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &page.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: rect.x, y: rect.y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                frame.rgba(),
                wgpu::TexelCopyBufferLayout {
                    offset: start,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: rect.width,
                    height: rect.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    fn page(
        &self,
        device: &wgpu::Device,
        (width, height): (u32, u32),
        corner: &wgpu::Buffer,
    ) -> Page {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("web pane"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("web pane"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry { binding: 1, resource: corner.as_entire_binding() },
            ],
        });
        Page { texture, bind_group, sequence: 0 }
    }
}

/// Tells once whether pages can be drawn: the software renderer has no
/// shaders.
pub fn probe<'a, Message: 'a>(
    found: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message, iced::Theme, iced::Renderer> {
    Element::new(Probe(Box::new(found)))
}

struct Probe<'a, Message>(Box<dyn Fn(bool) -> Message + 'a>);

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Probe<'_, Message> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::ZERO)
    }

    fn draw(
        &self,
        _: &Tree,
        _: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        renderer: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let shaders = matches!(renderer, iced::Renderer::Primary(_));
            shell.publish((self.0)(shaders));
        }
    }
}
