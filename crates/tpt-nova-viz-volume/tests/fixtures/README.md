# Volume test fixtures

- `CT_small.dcm`: a 128 x 128 signed 16-bit CT slice (explicit VR little endian, rescale slope 1,
  intercept -1024). It is the `CT_small.dcm` test file from pydicom
  (`src/pydicom/data/test_files/`), which pydicom distributes under the MIT licence. It is used by
  the `real_ct_tests` module in `src/dicom.rs`.
