//! Smooth CSG on meshes (`add/cut/intersect/union(..., blend=r)`): every operand becomes a
//! signed distance field sampled on one sparse voxel grid, the fields are combined with polynomial
//! smooth min/max of radius `r`, and the zero level is contoured by the same manifold-safe
//! Surface Nets core as `remesh`. Works with any watertight part, so organic shapes (bodies, faces,
//! creatures) are built from the existing primitives with rounded joints instead of hard seams.

use crate::boolean::BoolOp;
use crate::mesh::PolyMesh;

/// One operand folded onto the running result, left to right: `(op, mesh, blend radius)`.
/// A radius of `0` keeps a sharp joint for that operand (still on the shared grid).
pub type BlendOperand<'a> = (BoolOp, &'a PolyMesh, f64);

/// What happened during a smooth boolean, for warnings and the observation line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlendReport {
    /// Voxel edge actually used (model units).
    pub voxel: f64,
    /// The requested voxel was coarsened to stay inside the sample budget.
    pub coarsened: bool,
    /// Distance samples evaluated (sparse grid).
    pub samples: usize,
    /// Human-readable warnings (coarsening, a blend radius under 2 voxels, ...).
    pub warnings: Vec<String>,
}

/// Default voxel when the caller passes `voxel <= 0`: fine enough that the smallest blend radius
/// spans several cells, bounded by the sample budget.
pub const AUTO_VOXEL_PER_BLEND: f64 = 4.0;

/// Smooth boolean: starts from `base` and folds every operand left to right with its own blend
/// radius. `voxel <= 0` picks one automatically. The output is watertight and 2-manifold, carries
/// the base mesh's first material, and its faces are tagged `blend` with `op_id`.
pub fn smooth_boolean(
    base: &PolyMesh,
    operands: &[BlendOperand<'_>],
    voxel: f64,
    op_id: u32,
) -> Result<(PolyMesh, BlendReport), String> {
    let _ = (base, operands, voxel, op_id);
    Err("smooth_boolean: not implemented yet".into())
}
