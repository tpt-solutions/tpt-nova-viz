# Point cloud input formats

`tpt-nova-viz-pointcloud` reads these formats:

| Format | Extension | Reader | Notes |
|---|---|---|---|
| LAS 1.2 and 1.4, point formats 0–3, uncompressed | `.las` | `LasLoader` | Streams in batches. |
| PTS and XYZ text | `.pts`, `.xyz` | `AsciiLoader` | Streams. PTS may start with a point count line. |
| E57 (ASTM E2807) | `.e57` | `load_file` | Read in memory. Only valid Cartesian points are kept. |

## LAZ is not supported

LASzip-compressed files (`.laz`) are not decoded. The reader returns an `Unsupported` error that says to convert the file to LAS first. The same error comes from a `.las` file whose header has the LASzip flag set.

To convert a LAZ file, use a tool such as PDAL (`pdal translate in.laz out.las`) or LAStools (`laszip -i in.laz -o out.las`). Converting a file uncompresses it, so it takes more disk space.

LAZ support is the follow-up (TODO M6). A decoder is a large job, so it waits until users need it. The `laz` crate was removed for the Apache-only licence ban (see TODO Phase 9).
