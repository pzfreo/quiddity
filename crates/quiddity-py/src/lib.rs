//! CPython abi3 boundary. Geometry work runs with the GIL released.
//!
//! Every function here returns JSON text; the `quiddity` Python package turns it into dicts
//! and lists. Every failure is a `QuiddityError` (a `ValueError`) whose `code` is one of
//! `quiddity serve`'s error codes.
use pyo3::exceptions::{PyTypeError, PyUserWarning, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyInt, PyString};
use quiddity::{Part, RecognitionOptions, file_api, kernel::step, serve};
use std::ffi::CString;
use std::panic::{AssertUnwindSafe, catch_unwind};

mod pmi;

pyo3::create_exception!(
    quiddity,
    QuiddityError,
    PyValueError,
    "A refused call. `code` is the serve error code: bad_request, unreadable, broken_step, \
     broken_f3d, bad_document, internal, ..."
);

/// A failure with its serve error code.
struct Fail {
    code: &'static str,
    message: String,
}

impl Fail {
    /// A refused argument or operation (`bad_request`).
    fn bad(message: impl Into<String>) -> Self {
        Self {
            code: "bad_request",
            message: message.into(),
        }
    }
}

impl From<serve::Failure> for Fail {
    fn from(failure: serve::Failure) -> Self {
        Self {
            code: failure.code,
            message: failure.message,
        }
    }
}

fn raise(py: Python<'_>, fail: Fail) -> PyErr {
    let err = QuiddityError::new_err(fail.message);
    // A `QuiddityError` is a plain Python exception, so setting `code` cannot fail.
    let _ = err.value(py).setattr("code", fail.code);
    err
}

/// Catch before PyO3 can turn an unwind into a BaseException. All off-GIL
/// work, including manifest and PMI operations, goes through this boundary.
fn detached<T: Send>(py: Python<'_>, work: impl FnOnce() -> T + Send) -> PyResult<T> {
    catch_unwind(AssertUnwindSafe(|| py.detach(work))).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("non-string panic payload");
        raise(
            py,
            Fail {
                code: "internal",
                message: format!("internal: {message}"),
            },
        )
    })
}

/// [`detached`] work that can fail with a [`Fail`], raised as a `QuiddityError`.
fn run<T: Send>(py: Python<'_>, work: impl FnOnce() -> Result<T, Fail> + Send) -> PyResult<T> {
    detached(py, work)?.map_err(|fail| raise(py, fail))
}

/// What work gave, after a ``UserWarning`` at the caller where the reader could not resolve some of
/// the geometry: what is told of such a part can be wrong. One for a part, and the same one never
/// twice in a call. Another for each face of several regions: its number stands for all of them.
/// (Only the command line tells the other warnings.)
fn warned<T>(py: Python<'_>, (value, mut warnings): (T, Vec<String>)) -> PyResult<T> {
    warnings.retain(|w| serve::is_unread_geometry(w) || serve::is_region_warning(w));
    let mut told = std::collections::HashSet::new();
    warnings.retain(|w| told.insert(w.clone()));
    let category = py.get_type::<PyUserWarning>();
    for warning in &warnings {
        // A path can't hold a NUL; were there one, the text up to it is told.
        let text = CString::new(warning.split('\0').next().unwrap_or_default())?;
        // Level 2: the caller of the Python function that calls this one.
        PyErr::warn(py, &category, &text, 2)?;
    }
    Ok(value)
}

/// A part argument: an integer, or `"7"`/`"p7"` text (`serve::parse_part`); `None` for the
/// whole file.
fn part_arg(py: Python<'_>, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let Some(value) = value.filter(|v| !v.is_none()) else {
        return Ok(None);
    };
    if value.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(
            "part must be an int or \"pN\", not a bool",
        ));
    }
    if value.is_instance_of::<PyInt>() {
        return value
            .extract::<usize>()
            .map(Some)
            .map_err(|_| raise(py, Fail::bad("part must be a non-negative index")));
    }
    if let Ok(text) = value.cast::<PyString>() {
        return serve::parse_part(text.to_str()?)
            .map(Some)
            .map_err(|e| raise(py, Fail::bad(e)));
    }
    Err(PyTypeError::new_err("part must be an int or \"pN\""))
}

#[derive(Clone)]
enum Input {
    Path(String),
    Bytes(Vec<u8>),
}

impl Input {
    fn extract(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        if let Ok(value) = value.cast::<PyString>() {
            return Ok(Self::Path(value.to_str()?.to_owned()));
        }
        if let Ok(value) = value.cast::<PyBytes>() {
            return Ok(Self::Bytes(value.as_bytes().to_vec()));
        }
        Err(PyTypeError::new_err(
            "step must be a str path or STEP bytes",
        ))
    }

    /// The whole placed file, or its distinct part *part*.
    fn load(&self, part: Option<usize>) -> Result<Part, Fail> {
        match self {
            Self::Path(path) => serve::load_part_file(path, part),
            Self::Bytes(bytes) => serve::load_part_bytes("<bytes>", bytes.clone(), part),
        }
        .map_err(Fail::from)
    }

    fn name(&self) -> &str {
        match self {
            Self::Path(path) => path,
            Self::Bytes(_) => "<bytes>",
        }
    }

    /// The STEP text: a path's bytes, gunzipped when the name ends in `.gz`.
    fn bytes(self) -> Result<Vec<u8>, Fail> {
        match self {
            Self::Path(path) => {
                let unreadable = |e: std::io::Error| Fail {
                    code: "unreadable",
                    message: format!("{path}: {e}"),
                };
                let raw = std::fs::read(&path).map_err(unreadable)?;
                step::decode_step_file_bytes(std::path::Path::new(&path), raw).map_err(unreadable)
            }
            Self::Bytes(bytes) => Ok(bytes),
        }
    }

    fn recognition(
        self,
        part: Option<usize>,
        options: &RecognitionOptions,
    ) -> Result<(serve::RecognitionOutput, Vec<String>), Fail> {
        match self {
            Self::Path(path) => serve::recognise_file_part(&path, part, options),
            Self::Bytes(bytes) => serve::recognise_bytes_part("<bytes>", bytes, part, options),
        }
        .map_err(Fail::from)
    }

    fn fingerprints(
        self,
        part: Option<usize>,
        options: &RecognitionOptions,
    ) -> Result<(quiddity::Fingerprints, Vec<String>), Fail> {
        let (output, warnings) = self.recognition(part, options)?;
        Ok((output.recognition.fingerprints, warnings))
    }
}

/// A `file_api` result that failed for a reason of the call's arguments.
fn api<T>(result: Result<T, String>) -> Result<T, Fail> {
    api_code("bad_request", result)
}

/// A `file_api` result whose failure is the kernel refusing the STEP text (`broken_step`).
fn api_step<T>(result: Result<T, String>) -> Result<T, Fail> {
    api_code("broken_step", result)
}

fn api_code<T>(code: &'static str, result: Result<T, String>) -> Result<T, Fail> {
    result.map_err(|message| Fail { code, message })
}

/// The options of one call: ``integration_budget`` is the most work units (integrand
/// evaluations) one face's integration may take; a face that would take more is refused.
fn options(
    py: Python<'_>,
    integration_budget: Option<u64>,
    k_factor: Option<f64>,
) -> PyResult<RecognitionOptions> {
    let mut options = RecognitionOptions::default();
    options.integration_budget = integration_budget;
    if let Some(k_factor) = k_factor {
        options
            .set_k_factor(k_factor)
            .map_err(|e| raise(py, Fail::bad(e.to_string())))?;
    }
    Ok(options)
}

#[pyfunction]
#[pyo3(signature = (step, integration_budget=None, *, k_factor=None, part=None))]
fn recognise(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    integration_budget: Option<u64>,
    k_factor: Option<f64>,
    part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let part = part_arg(py, part)?;
    let options = options(py, integration_budget, k_factor)?;
    let told = run(py, || {
        let (output, warnings) = input.recognition(part, &options)?;
        Ok((api(file_api::json(&output))?, warnings))
    })?;
    warned(py, told)
}

/// Return complete recognition and evidence as JSON from shared analysis.
///
/// Evidence uses part coordinates whenever a frame is inferred, and file coordinates
/// otherwise. This choice is automatic; there is no independent ``framed`` argument.
/// Use ``evidence(step, framed=False)`` for fixed file coordinates, or the existing
/// ``evidence`` API with its explicit ``framed`` option for caller-selected framing.
/// Recognition document parameters remain in file coordinates. An evidence refusal
/// preserves recognition and is reported in ``evidence_error`` with ``evidence: null``.
#[pyfunction]
#[pyo3(signature = (step, *, k_factor=None))]
fn recognise_with_evidence(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    k_factor: Option<f64>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let options = options(py, None, k_factor)?;
    let told = run(py, || {
        let (path, bytes) = match input {
            Input::Path(path) => {
                // Separate "cannot be read" from a refusal of what was read.
                let bytes = std::fs::read(&path).map_err(|e| Fail {
                    code: "unreadable",
                    message: format!("{path}: {e}"),
                })?;
                (path, bytes)
            }
            Input::Bytes(bytes) => ("<bytes>".to_owned(), bytes),
        };
        api_step(file_api::recognise_with_evidence_all_warned(
            &path, bytes, &options,
        ))
    })?;
    warned(py, told)
}

#[pyfunction]
#[pyo3(signature = (step, framed=false, integration_budget=None, *, k_factor=None, part=None))]
fn evidence(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    framed: bool,
    integration_budget: Option<u64>,
    k_factor: Option<f64>,
    part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let part = part_arg(py, part)?;
    let options = options(py, integration_budget, k_factor)?;
    let told = run(py, || {
        // Evidence reads only the recognition caches: no second copy of the geometry (#527).
        let part = input.load(part)?.into_recognition_part();
        let mut warnings: Vec<String> = serve::unread_geometry(input.name(), &part)
            .into_iter()
            .collect();
        warnings.extend(serve::region_warnings(input.name(), &part));
        let json = api(file_api::evidence_with(&part, framed, &options))?;
        Ok((json, warnings))
    })?;
    warned(py, told)
}

#[pyfunction]
#[pyo3(signature = (step, face, *, part=None))]
fn anchor(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    face: usize,
    part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let part = part_arg(py, part)?;
    run(py, || api(file_api::anchor(&input.load(part)?, face)))
}

/// Anchors of several faces from one parse: a JSON array of ``anchor`` results, in the order
/// asked (all faces in index order when ``faces`` is omitted). A face with no provable point
/// has ``point`` and ``uv`` null and the reason in ``refused``.
#[pyfunction]
#[pyo3(signature = (step, faces=None, *, part=None))]
fn anchors(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    faces: Option<Vec<usize>>,
    part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let part = part_arg(py, part)?;
    run(py, || {
        api(file_api::anchors(&input.load(part)?, faces.as_deref()))
    })
}

#[pyfunction]
#[pyo3(signature = (step, integration_budget=None, *, part=None))]
fn fingerprints(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    integration_budget: Option<u64>,
    part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    let part = part_arg(py, part)?;
    let options = options(py, integration_budget, None)?;
    let told = run(py, || {
        let (fingerprints, warnings) = input.fingerprints(part, &options)?;
        Ok((api(file_api::json(&fingerprints))?, warnings))
    })?;
    warned(py, told)
}

/// One revision for ``correspond``: STEP (a path or bytes), or fingerprints already made, as the
/// JSON text of ``fingerprints`` or of a recognition result that holds them (a str or bytes
/// whose first non-blank character is ``{``). Stored fingerprints of an earlier version are read
/// as far as ``correspond`` reads that version.
enum Revision {
    Step(Input),
    Fingerprints(String),
}

impl Revision {
    fn extract(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        let json = |text: &str| text.trim_start().starts_with('{');
        if let Ok(text) = value.cast::<PyString>() {
            let text = text.to_str()?;
            if json(text) {
                return Ok(Self::Fingerprints(text.to_owned()));
            }
        } else if let Ok(bytes) = value.cast::<PyBytes>()
            && let Ok(text) = std::str::from_utf8(bytes.as_bytes())
            && json(text)
        {
            return Ok(Self::Fingerprints(text.to_owned()));
        }
        Input::extract(value).map(Self::Step)
    }

    fn fingerprints(
        self,
        which: &str,
        part: Option<usize>,
    ) -> Result<(quiddity::Fingerprints, Vec<String>), Fail> {
        match self {
            Self::Step(input) => input.fingerprints(part, &RecognitionOptions::default()),
            Self::Fingerprints(_) if part.is_some() => Err(Fail::bad(format!(
                "the {which} revision is fingerprints already made; a part applies only to a \
                 STEP file"
            ))),
            Self::Fingerprints(text) => {
                let value = serde_json::from_str(&text).map_err(|e| Fail {
                    code: "bad_document",
                    message: format!("the {which} revision is not JSON: {e}"),
                })?;
                serve::fingerprints_value(value, &format!("the {which} revision"))
                    .map(|fingerprints| (fingerprints, Vec::new()))
                    .map_err(Fail::from)
            }
        }
    }
}

/// Match the old revision's features and faces to the new one's, as JSON. Each revision is STEP
/// (a path or bytes) or fingerprints JSON (``fingerprints``' output, or a recognition result
/// holding them). The result's ``verdict`` is ``unchanged``, ``symmetric`` or ``changed``.
/// ``part`` is the distinct part of both revisions, or ``old_part`` and ``new_part`` of each,
/// when the revision is STEP.
#[pyfunction]
#[pyo3(signature = (old, new, *, part=None, old_part=None, new_part=None))]
fn correspond(
    py: Python<'_>,
    old: &Bound<'_, PyAny>,
    new: &Bound<'_, PyAny>,
    part: Option<&Bound<'_, PyAny>>,
    old_part: Option<&Bound<'_, PyAny>>,
    new_part: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    let old = Revision::extract(old)?;
    let new = Revision::extract(new)?;
    let (both, old_part, new_part) = (
        part_arg(py, part)?,
        part_arg(py, old_part)?,
        part_arg(py, new_part)?,
    );
    if both.is_some() && (old_part.is_some() || new_part.is_some()) {
        return Err(raise(
            py,
            Fail::bad("part is the part of both revisions; give it, or old_part and new_part"),
        ));
    }
    let told = run(py, || {
        let (old, mut warnings) = old.fingerprints("old", old_part.or(both))?;
        let (new, more) = new.fingerprints("new", new_part.or(both))?;
        warnings.extend(more);
        let result = serve::correspond(&old, &new)?;
        Ok((api(file_api::json(&result))?, warnings))
    })?;
    warned(py, told)
}

/// `quiddity parts`, with the CLI's trailing newline.
#[pyfunction]
fn parts(py: Python<'_>, step: &Bound<'_, PyAny>) -> PyResult<String> {
    let input = Input::extract(step)?;
    run(py, || {
        let bytes = input.bytes()?;
        api_step(file_api::parts(&bytes, &bytes))
    })
}

/// Signed volume, centroid and inertia tensor of one solid, as JSON.
#[pyfunction]
#[pyo3(signature = (step, solid=0, point=None))]
fn solid_inertia(
    py: Python<'_>,
    step: &Bound<'_, PyAny>,
    solid: usize,
    point: Option<[f64; 3]>,
) -> PyResult<String> {
    let input = Input::extract(step)?;
    if point.is_some_and(|p| p.iter().any(|x| !x.is_finite())) {
        return Err(raise(py, Fail::bad("point must have finite coordinates")));
    }
    run(py, || {
        let part = input.load(None)?;
        api(file_api::json(&part.solid_inertia(solid).map(|inertia| {
            serde_json::json!({
                "volume": inertia.volume,
                "centroid": inertia.centroid,
                "tensor": point.map_or(inertia.tensor, |p| inertia.about(p)),
            })
        })))
    })
}

#[pyfunction]
fn step_entities(py: Python<'_>, step: &Bound<'_, PyAny>) -> PyResult<String> {
    let input = Input::extract(step)?;
    run(py, || api_step(file_api::step_entities(input.bytes()?)))
}

/// `quiddity validate`'s report: the file checked against the AP242 EXPRESS schema.
#[pyfunction]
fn validate(py: Python<'_>, step: &Bound<'_, PyAny>) -> PyResult<String> {
    let input = Input::extract(step)?;
    run(py, || {
        api_step(file_api::validate(input.bytes()?).and_then(|r| file_api::json(&r)))
    })
}

/// JSON conversion belongs to the small Python facade; scanning/reading stays off the GIL.
#[pyfunction]
#[pyo3(signature = (path, out=None))]
fn _manifest(py: Python<'_>, path: String, out: Option<String>) -> PyResult<String> {
    run(py, || {
        api((|| {
            let manifest = file_api::manifest(&path, &Default::default())?;
            let json = file_api::json(&manifest)?;
            if let Some(out) = out {
                std::fs::write(&out, &json).map_err(|e| format!("{out}: {e}"))?;
            }
            Ok::<_, String>(json)
        })())
    })
}

/// One immutable parsed manifest, reused across a lazy Python iteration.
#[pyclass(frozen)]
struct ManifestHandle {
    manifest: step::manifest::Manifest,
    options: RecognitionOptions,
}

#[pymethods]
impl ManifestHandle {
    #[new]
    #[pyo3(signature = (manifest_json, *, k_factor=None))]
    fn new(py: Python<'_>, manifest_json: String, k_factor: Option<f64>) -> PyResult<Self> {
        let options = options(py, None, k_factor)?;
        detached(py, || {
            serde_json::from_str(&manifest_json)
                .map(|manifest| Self { manifest, options })
                .map_err(|e| e.to_string())
        })?
        .map_err(|e| raise(py, Fail::bad(e)))
    }

    #[staticmethod]
    #[pyo3(signature = (path, parts=None, *, k_factor=None))]
    fn from_path(
        py: Python<'_>,
        path: String,
        parts: Option<Vec<String>>,
        k_factor: Option<f64>,
    ) -> PyResult<Self> {
        let options = options(py, None, k_factor)?;
        detached(py, || -> Result<Self, String> {
            let input =
                std::io::BufReader::new(std::fs::File::open(&path).map_err(|e| e.to_string())?);
            let manifest = if let Some(parts) = parts {
                step::manifest::Manifest::read_selected(input, &parts, |_| Ok(()))
                    .map_err(|e| e.to_string())?
            } else {
                serde_json::from_reader(input).map_err(|e| e.to_string())?
            };
            Ok(Self { manifest, options })
        })?
        .map_err(|e| raise(py, Fail::bad(e)))
    }

    #[pyo3(signature = (parts=None))]
    fn product_ids(&self, py: Python<'_>, parts: Option<Vec<String>>) -> PyResult<Vec<String>> {
        detached(py, || {
            file_api::product_ids(&self.manifest, parts.as_deref())
        })?
        .map_err(|e| raise(py, Fail::bad(e)))
    }

    fn recognise(&self, py: Python<'_>, path: String, product_id: String) -> PyResult<String> {
        detached(py, || {
            file_api::recognise_product_with_options(
                &path,
                &self.manifest,
                &product_id,
                &self.options,
            )
        })?
        .map_err(|e| raise(py, Fail::bad(e)))
        .and_then(|told| warned(py, told))
    }
}

#[pyfunction]
fn capabilities(py: Python<'_>) -> PyResult<String> {
    detached(py, || format!("{}\n", file_api::capabilities()))
}

#[pyfunction]
fn cli(py: Python<'_>, argv: Vec<String>) -> PyResult<u8> {
    detached(py, || quiddity::cli::main(&argv))
}

// Compiled only into dedicated test builds, never into release wheels.
#[cfg(feature = "test-panic")]
#[pyfunction]
fn _test_panic(py: Python<'_>, kind: u8) -> PyResult<()> {
    detached(py, || match kind {
        0 => panic!("forced internal panic"),
        1 => std::panic::panic_any(String::from("forced owned panic")),
        _ => std::panic::panic_any(42_u8),
    })
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("QuiddityError", m.py().get_type::<QuiddityError>())?;
    #[cfg(feature = "test-panic")]
    m.add_function(wrap_pyfunction!(_test_panic, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(recognise, m)?)?;
    m.add_function(wrap_pyfunction!(_manifest, m)?)?;
    m.add_class::<ManifestHandle>()?;
    m.add_function(wrap_pyfunction!(recognise_with_evidence, m)?)?;
    m.add_function(wrap_pyfunction!(evidence, m)?)?;
    m.add_function(wrap_pyfunction!(anchor, m)?)?;
    m.add_function(wrap_pyfunction!(anchors, m)?)?;
    m.add_function(wrap_pyfunction!(fingerprints, m)?)?;
    m.add_function(wrap_pyfunction!(correspond, m)?)?;
    m.add_function(wrap_pyfunction!(parts, m)?)?;
    m.add_function(wrap_pyfunction!(step_entities, m)?)?;
    m.add_function(wrap_pyfunction!(validate, m)?)?;
    m.add_function(wrap_pyfunction!(solid_inertia, m)?)?;
    m.add_function(wrap_pyfunction!(capabilities, m)?)?;
    m.add_function(wrap_pyfunction!(cli, m)?)?;
    pmi::register(m)?;
    Ok(())
}
