use std::sync::Arc;

use glam::UVec2;
use hashbrown::HashMap;
use openfo4_render::api::{
    CommandQueue, FragmentStage, PipelineStage, RenderPassColorAttachment, RenderPassDescriptor,
    Sampler, Texture, TextureRegion, TextureViewDescriptor, VertexStage,
};
use openfo4_render::backend::{
    AddressMode, ClearValue, ColorTargetState, DescriptorType, FilterMode, FrontFace,
    ImageDataLayout, LoadOp, PrimitiveTopology, SamplerDescriptor, ShaderStages, StoreOp,
    TextureDescriptor, TextureFormat, TextureUsage,
};
use openfo4_render::graph::{Node, RenderContext, SlotLabel};
use openfo4_render::texture::MipImage;
use openfo4_shaderlib::pipeline::{Pipeline, PipelineBinding, PipelineConfig, ShaderConfig};
use openfo4_shaderlib::{ShaderSource, include_shader};
use openfo4_tracing::trace_span;
use parking_lot::Mutex;

static VS_SHADER: ShaderSource =
    include_shader!("/openfo4_core_pipeline/shaders/post_process_vs.wgsl");
static FS_SHADER: ShaderSource =
    include_shader!("/openfo4_core_pipeline/shaders/post_process.wgsl");

pub struct PostProcessPass {
    sampler: Sampler,
    src: SlotLabel,
    dst: SlotLabel,
    new_lut: Arc<Mutex<Option<MipImage>>>,
    lut: Mutex<Texture>,
    pipelines: Mutex<HashMap<TextureFormat, Pipeline<ColorTargetState>>>,
}

impl PostProcessPass {
    pub fn new(
        queue: &CommandQueue<'_>,
        src: SlotLabel,
        dst: SlotLabel,
        new_lut: Arc<Mutex<Option<MipImage>>>,
    ) -> Self {
        let sampler = queue.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: FilterMode::Linear,
            compare: None,
        });

        let lut = queue.create_texture(&TextureDescriptor {
            size: UVec2::ONE,
            mip_levels: 1,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsage::TEXTURE_BINDING | TextureUsage::TRANSFER_DST,
        });
        queue.write_texture(
            TextureRegion {
                texture: &lut,
                mip_level: 0,
            },
            &[0, 0, 0, 0],
            ImageDataLayout {
                format: TextureFormat::Rgba8Unorm,
            },
        );

        Self {
            sampler,
            src,
            dst,
            new_lut,
            lut: Mutex::new(lut),
            pipelines: Mutex::default(),
        }
    }
}

impl Node for PostProcessPass {
    fn render(&self, ctx: &mut RenderContext<'_, '_>) {
        let _span = trace_span!("PostProcessPass::render").entered();

        let mut lut = self.lut.lock();
        if let Some(img) = self.new_lut.lock().take() {
            *lut = ctx.queue.create_texture(&TextureDescriptor {
                format: img.format(),
                size: UVec2::new(img.root().width(), img.root().height()),
                mip_levels: 1,
                usage: TextureUsage::TEXTURE_BINDING | TextureUsage::TRANSFER_DST,
            });
            ctx.queue.write_texture(
                TextureRegion {
                    texture: &lut,
                    mip_level: 0,
                },
                img.root().as_bytes(),
                ImageDataLayout {
                    format: img.format(),
                },
            );
        }

        let input = ctx.read::<Texture>(self.src).unwrap().clone();
        let output = ctx.read::<Texture>(self.dst).unwrap().clone();

        let mut pipelines = self.pipelines.lock();
        let pipeline = pipelines
            .entry(output.format())
            .or_insert_with(|| make_pipeline(output.format()));

        let mut pass = pipeline.prepare(ctx.queue);

        let input = input.create_view(&TextureViewDescriptor::default());
        pass.set("t_texture", ShaderStages::FRAGMENT, &input);
        pass.set("t_sampler", ShaderStages::FRAGMENT, &self.sampler);
        let lut = lut.create_view(&TextureViewDescriptor::default());
        pass.set("t_lut", ShaderStages::FRAGMENT, &lut);

        let mut pass = pass.run_render_pass(&RenderPassDescriptor {
            name: "Post Process",
            color_attachments: &[RenderPassColorAttachment {
                target: &output.create_view(&TextureViewDescriptor::default()),
                load_op: LoadOp::Clear(ClearValue::BLACK),
                store_op: StoreOp::Store,
            }],
            depth_stencil_attachment: None,
        });

        pass.draw(0..3, 0..1);
    }
}

fn make_pipeline(format: TextureFormat) -> Pipeline<ColorTargetState> {
    let target = ColorTargetState {
        format,
        blend: None,
    };

    Pipeline::new_with_ctx(
        PipelineConfig {
            shaders: vec![
                ShaderConfig { source: &VS_SHADER },
                ShaderConfig { source: &FS_SHADER },
            ],
            bindings: vec![
                // FIXME: We're currently also setting the vertex `VERTEX` because
                // shader stage access reflection does not currently work well with
                // multiple entry points in a single shader.
                PipelineBinding {
                    name: "t_texture",
                    stages: ShaderStages::FRAGMENT,
                    kind: DescriptorType::Texture,
                },
                PipelineBinding {
                    name: "t_sampler",
                    stages: ShaderStages::FRAGMENT,
                    kind: DescriptorType::Sampler,
                },
                PipelineBinding {
                    name: "t_lut",
                    stages: ShaderStages::FRAGMENT,
                    kind: DescriptorType::Texture,
                },
            ],
            builder: Box::new(|_queue, shaders, target| {
                vec![
                    PipelineStage::Vertex(VertexStage {
                        shader: &shaders[0],
                        entry: "vs_main",
                        topology: PrimitiveTopology::TriangleList,
                        spec_consts: Default::default(),
                    }),
                    PipelineStage::Fragment(FragmentStage {
                        shader: &shaders[1],
                        entry: "fs_main",
                        targets: core::slice::from_ref(target),
                        front_face: FrontFace::Ccw,
                        cull_mode: None,
                        depth_stencil_state: None,
                        spec_consts: Default::default(),
                    }),
                ]
            }),
        },
        target,
    )
}
