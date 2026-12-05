// SPDX-License-Identifier: MIT OR Apache-2.0
use crate::{Curve, VolumeGenerator};
use std::path::PathBuf;
use tpt_nova_ecs::Component;
use tpt_nova_viz_core::{Color, UVec3, Vec3};

/// On-disk scalar layouts for headerless raw volumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeFormat {
    Raw8,
    Raw16,
    Float32,
}

pub enum VolumeDataSource {
    Raw { path: PathBuf, format: VolumeFormat },
    Dicom { path: PathBuf },
    Nrrd { path: PathBuf },
    Generated { generator: Box<dyn VolumeGenerator> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransferControlPoint {
    pub value: f32,
    pub color: Color,
}

/// Maps scalar values to colour (control points) and opacity (curve).
#[derive(Debug, Clone, PartialEq)]
pub struct TransferFunction {
    pub control_points: Vec<TransferControlPoint>,
    pub opacity_curve: Curve,
}

impl Default for TransferFunction {
    /// Grey ramp with linear opacity over `0.0..=1.0`.
    fn default() -> Self {
        Self {
            control_points: vec![
                TransferControlPoint {
                    value: 0.0,
                    color: Color::BLACK,
                },
                TransferControlPoint {
                    value: 1.0,
                    color: Color::WHITE,
                },
            ],
            opacity_curve: Curve::linear(0.0, 1.0, 0.0, 1.0),
        }
    }
}

/// A volume entity.
pub struct VolumeData {
    pub dimensions: UVec3,
    pub voxel_size: Vec3,
    pub data: VolumeDataSource,
    pub transfer_function: TransferFunction,
    pub sampling_rate: f32,
}

impl Component for VolumeData {}
