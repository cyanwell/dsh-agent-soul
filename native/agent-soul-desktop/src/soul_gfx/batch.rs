//! `soul_gfx::batch` —— 常驻 GPU 共享 Quad 几何缓冲 (`VAO + VBO`) 与多表面批处理队列。

use crate::soul_gfx::{SdfSurfaceStyle, build_sdf_surface_shapes};
use eframe::glow::{self, HasContext};
use egui::{Painter, Rect, Shape};

/// 进程级单份常驻全屏/视口单位矩形 VAO + VBO（零每帧缓冲分配）。
pub struct SharedQuadGeometry {
    pub vao: glow::VertexArray,
    pub vbo: glow::Buffer,
}

impl SharedQuadGeometry {
    /// 创建静态 6 顶点 `[-1, 1]^2` 双三角形缓冲。
    ///
    /// # Safety
    /// 必须在有效 OpenGL 3.3 上下文中调用。
    pub unsafe fn create(gl: &glow::Context) -> Result<Self, String> {
        let vao = gl
            .create_vertex_array()
            .map_err(|e| format!("soul_gfx create_vertex_array failed: {e}"))?;
        let vbo = gl
            .create_buffer()
            .map_err(|e| format!("soul_gfx create_buffer failed: {e}"))?;

        let quad: [f32; 12] = [
            -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
        ];
        let bytes = std::slice::from_raw_parts(
            quad.as_ptr() as *const u8,
            std::mem::size_of_val(&quad),
        );

        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_vertex_array(None);

        Ok(Self { vao, vbo })
    }

    #[inline]
    pub unsafe fn draw(&self, gl: &glow::Context) {
        gl.bind_vertex_array(Some(self.vao));
        gl.draw_arrays(glow::TRIANGLES, 0, 6);
    }

    pub unsafe fn destroy(&self, gl: &glow::Context) {
        gl.delete_buffer(self.vbo);
        gl.delete_vertex_array(self.vao);
    }
}

/// 面向同一列表/网格内多张 SDF 卡片的批量收集器（合并为单组 `Shape::Vec` 提交给 `egui::Painter`）。
#[allow(dead_code)]
#[derive(Default)]
pub struct SdfSurfaceBatch {
    shapes: Vec<Shape>,
    surface_count: usize,
}

#[allow(dead_code)]
impl SdfSurfaceBatch {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            shapes: Vec::with_capacity(cap * 3),
            surface_count: 0,
        }
    }

    pub fn push(&mut self, rect: Rect, style: &SdfSurfaceStyle) {
        if rect.width() < 2.0 || rect.height() < 2.0 {
            return;
        }
        self.shapes.extend(build_sdf_surface_shapes(rect, style));
        self.surface_count += 1;
    }

    pub fn surface_count(&self) -> usize {
        self.surface_count
    }

    pub fn into_shapes(self) -> Vec<Shape> {
        self.shapes
    }

    pub fn flush(self, painter: &Painter) {
        if !self.shapes.is_empty() {
            painter.add(Shape::Vec(self.shapes));
        }
    }
}
