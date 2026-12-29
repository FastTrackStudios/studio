use kurbo::Size;

use crate::drawing::Drawing;
use crate::instance::{Instance, SHAPE};
use crate::shapes::{SIDE, Shapes};

/// Something painted once, to be placed as often as it's shown the same.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    instances: Vec<Instance>,
    refused: bool,
    /// How often the atlas had been emptied when it was made.
    emptied: u64,
}

impl Picture {
    /// Whether the card draws all of it as it was painted. One that isn't
    /// whole (a picture in it, a slanted box, a clip with round corners)
    /// is to be drawn another way.
    #[must_use]
    pub fn whole(&self) -> bool {
        !self.refused
    }
}

/// The pictures of a frame, and what the graphics card keeps between frames.
#[derive(Default)]
pub struct Card {
    placed: Vec<Instance>,
    shapes: Shapes,
    device: Option<OnDevice>,
    ready: bool,
}

/// What the instances are blended on, colours premultiplied.
const SHEET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What was made on one device, for textures of one format.
struct OnDevice {
    format: wgpu::TextureFormat,
    /// The instances onto the sheet.
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    frame: wgpu::Buffer,
    shapes: wgpu::Texture,
    instances: wgpu::Buffer,
    /// The sheet into the texture asked for.
    parted: wgpu::RenderPipeline,
    sheet: Option<Sheet>,
}

struct Sheet {
    size: (u32, u32),
    view: wgpu::TextureView,
    bindings: wgpu::BindGroup,
}

impl Card {
    /// It will draw on a new device (a window's): nothing made on another is
    /// kept. Until then, and after [`Card::leave_device`], it isn't
    /// [`Card::ready`].
    pub fn enter_device(&mut self) {
        self.device = None;
        self.ready = true;
    }

    /// Its device is gone: until the next one, others draw.
    pub fn leave_device(&mut self) {
        self.device = None;
        self.ready = false;
        self.placed.clear();
    }

    /// Whether there is a graphics card to draw with.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// What `paint` paints, in pixels.
    pub fn picture(&mut self, paint: impl FnOnce(&mut Drawing<'_>)) -> Picture {
        let mut drawing = Drawing::on(&mut self.shapes);
        paint(&mut drawing);
        Picture {
            refused: drawing.refused,
            instances: drawing.instances,
            emptied: self.shapes.emptied,
        }
    }

    /// Whether this frame had a shape the atlas found no room for: a picture
    /// that isn't whole may be so for that alone.
    #[must_use]
    pub fn full(&self) -> bool {
        self.shapes.full
    }

    /// Whether `picture` can still be placed: it can't once the atlas it
    /// took its shapes from was emptied for others.
    #[must_use]
    pub fn holds(&self, picture: &Picture) -> bool {
        picture.emptied == self.shapes.emptied || picture.instances.iter().all(|instance| instance.kind != SHAPE)
    }

    /// A new frame: nothing is placed, and there is room for its shapes.
    pub fn clear(&mut self) {
        self.placed.clear();
        self.shapes.make_room();
    }

    /// `picture`, `right` whole pixels along, over what is placed already, in
    /// a window of `size` pixels.
    pub fn place(&mut self, picture: &Picture, right: i32, size: Size) {
        let window = [0.0, 0.0, size.width as f32, size.height as f32];
        let placed = picture
            .instances
            .iter()
            .filter_map(|instance| instance.placed(right as f32, window));
        self.placed.extend(placed);
    }

    /// How many boxes and shapes this frame has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.placed.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    /// Draw what is placed into `target` (a texture of `format`, `size`
    /// pixels), as vello leaves a texture: a colour as it is, beside how much
    /// there is of it. Where nothing is placed `target` stays; elsewhere what
    /// it held is replaced.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) {
        if self.placed.is_empty() {
            return;
        }
        let _span = tracing::info_span!("card.draw", instances = self.placed.len()).entered();
        if self.device.as_ref().is_none_or(|on| on.format != format) {
            // How long a mixer opened waits for it.
            let _made = tracing::info_span!("card.device").entered();
            self.device = Some(OnDevice::new(device, format));
            self.shapes.fresh = Some((0, SIDE));
        }
        let Some(on) = &mut self.device else { return };
        if let Some((from, to)) = self.shapes.fresh.take() {
            on.take_shapes(queue, &self.shapes.texels, (from, to));
        }
        queue.write_buffer(&on.frame, 0, bytemuck::cast_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]));
        let bytes: &[u8] = bytemuck::cast_slice(&self.placed);
        if bytes.len() as u64 > on.instances.size() {
            on.instances = instances(device, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&on.instances, 0, bytes);
        let sheet = match on.sheet.take().filter(|sheet| sheet.size == size) {
            Some(sheet) => sheet,
            None => Sheet::new(device, &on.parted, size),
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("card") });
        {
            let mut drawn = pass(&mut encoder, &sheet.view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            drawn.set_pipeline(&on.pipeline);
            drawn.set_bind_group(0, &on.bindings, &[]);
            drawn.set_vertex_buffer(0, on.instances.slice(..bytes.len() as u64));
            drawn.draw(0..4, 0..self.placed.len() as u32);
        }
        {
            let mut given = pass(&mut encoder, target, wgpu::LoadOp::Load);
            given.set_pipeline(&on.parted);
            given.set_bind_group(0, &sheet.bindings, &[]);
            given.draw(0..3, 0..1);
        }
        on.sheet = Some(sheet);
        queue.submit([encoder.finish()]);
    }
}

fn pass<'a>(encoder: &'a mut wgpu::CommandEncoder, view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("card"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl Sheet {
    fn new(device: &wgpu::Device, parted: &wgpu::RenderPipeline, size: (u32, u32)) -> Sheet {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("card sheet"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHEET,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("card sheet"),
            layout: &parted.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        Sheet { size, view, bindings }
    }
}

fn instances(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("card instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl OnDevice {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> OnDevice {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("card"),
            source: wgpu::ShaderSource::Wgsl(include_str!("card.wgsl").into()),
        });
        let shapes = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("card shapes"),
            size: wgpu::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("card frame"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("card"),
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX, uniform),
                entry(1, wgpu::ShaderStages::FRAGMENT, texture),
            ],
        });
        let view = shapes.create_view(&wgpu::TextureViewDescriptor::default());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("card"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("card"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Uint32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("card"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SHEET,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let parted = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("card sheet"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("everywhere"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("parted"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        OnDevice {
            format,
            parted,
            sheet: None,
            pipeline,
            bindings,
            frame,
            shapes,
            instances: instances(device, 1 << 16),
        }
    }

    /// Rows `from` to `to` of the atlas.
    fn take_shapes(&self, queue: &wgpu::Queue, texels: &[u8], (from, to): (u32, u32)) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.shapes,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: from, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &texels[(from * SIDE) as usize..(to * SIDE) as usize],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIDE),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: SIDE,
                height: to - from,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[cfg(test)]
mod tests;
