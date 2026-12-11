# tpt-nova-viz

Facade crate for [tpt-nova-viz](../../README.md). It re-exports every subsystem behind a feature flag, and registers resources, systems and drivers with `tpt-nova-ecs` and `tpt-nova-drivers`.

## Modules

Each enabled subsystem is re-exported as a module of the facade: `tpt_nova_viz::pointcloud`, `cad`, `measure`, `annotate`, `volume`, `camera` and `export`. `core` re-exports `tpt-nova-viz-core`.

## Features

`default` enables all of them. Disable a subsystem by turning off its feature:

`pointcloud`, `cad`, `measure`, `annotate`, `volume`, `camera`, `export`.

The render systems live in the subsystem crates behind their own `render` feature (for example `tpt-nova-viz-cad/render`). They draw with the CPU renderer `tpt-nova-viz-soft`. The facade does not enable them, so a host that draws the scene adds those systems to its own schedule.

## Installing into a world

```rust,ignore
use tpt_nova_drivers::DriverRegistry;
use tpt_nova_ecs::{Schedule, World};

let mut world = World::new();
let mut schedule = Schedule::new();
let registry = DriverRegistry::new();

tpt_nova_viz::install_resources(&mut world);
tpt_nova_viz::install_systems(&mut schedule);
tpt_nova_viz::install_drivers(&registry)?;
```

- `install_resources` inserts the default resources the enabled subsystems expect.
- `install_systems` adds one stage per subsystem, in the order given by `stages`.
- `install_drivers` registers and activates `measurement_calc`, `pointcloud_lod` and `viz_camera_control` at version 1.0.0. Installing twice returns `InstallError::Registry`.

## Examples

```sh
cargo run -p tpt-nova-viz --example pipeline
```

## Testing

```sh
cargo test -p tpt-nova-viz
```

The integration tests cover driver hot-swap through the real `DriverRegistry` (`tests/hot_swap.rs`), and accuracy and export end to end (`tests/accuracy_and_export.rs`).

## Part of tpt-nova-viz

See the [workspace overview](../../README.md) for the full crate list.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted as issues only; see [CONTRIBUTING.md](../../CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](../../LICENSE-APACHE) or [MIT license](../../LICENSE-MIT) at your option.
