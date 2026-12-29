//! `POST /v1/templates` (and the console's): a template built from an image.
use super::{object, only, valid_name, Fail};
use crate::json::J;

pub const TEMPLATE: &[&str] = &["name", "image", "size_mib", "memory_mib", "max_processes", "auth", "force_rebuild", "samples"];

/// What a template is to be. The server first looks whether it is there already, and how many there are; what `rest` says is
/// checked only after that, as it always was. The fields are private: only `parse` builds one, so every value has been checked
/// at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::templates::Build;
/// fn f(b: Build) -> String {
///     b.name
/// }
/// ```
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::templates::Build;
/// fn f(mut b: Build) { b.force_rebuild = true; }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// Valid, and not `default`.
    name: String,
    /// Not empty; which registries may be asked is the server's to say.
    image: String,
    /// 32 to the largest image the server takes; given or not (then up to 2048).
    size_mib: u64,
    size_given: bool,
    /// User and password for the registry.
    auth: Option<(String, String)>,
    force_rebuild: bool,
    rest: Result<Rest, Fail>,
}
/// The rest of a build. The fields are private: only `Build::parse` builds one, so every value has been checked at the door.
/// ```compile_fail,E0616
/// # use snowglob_base_edge::api::templates::Rest;
/// let r = Rest { samples: vec![], memory_mib: None, processes: None };
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rest {
    /// At most 16 shell commands of at most 16 KiB each, tried on a copy beforehand.
    samples: Vec<String>,
    /// At least 16.
    memory_mib: Option<u64>,
    /// At least 8.
    processes: Option<u64>,
}
impl Build {
    /// `most`: the largest image the server takes, MiB.
    pub fn parse(b: &[u8], most: u64) -> Result<Build, Fail> {
        let b = object(b)?;
        only(&b, "", TEMPLATE)?;
        only(b.get("auth"), "auth.", &["username", "password"])?;
        let name = b.get("name").str().filter(|n| valid_name(n) && *n != "default");
        let name = name.ok_or((400, "'name' must be 1-64 letters, digits, '-', '_' or '.', and not 'default'".to_string()))?;
        let image = b.get("image").str().filter(|i| !i.is_empty()).ok_or((400, "'image' is required".to_string()))?;
        let size_mib = match b.get("size_mib") {
            J::Null => most.min(2048),
            v => v.u64().filter(|v| (32..=most).contains(v)).ok_or((400, format!("'size_mib' must be 32 to {most}")))?,
        };
        let a = b.get("auth");
        let auth = a.get("username").str().zip(a.get("password").str()).map(|(u, p)| (u.into(), p.into()));
        Ok(Build {
            name: name.into(),
            image: image.into(),
            size_mib,
            size_given: b.get("size_mib") != &J::Null,
            auth,
            force_rebuild: b.get("force_rebuild").bool(),
            rest: Build::rest(&b),
        })
    }
    fn rest(b: &J) -> Result<Rest, Fail> {
        let samples = match b.get("samples") {
            J::Null => vec![],
            J::Arr(l) if l.len() <= 16 => l
                .iter()
                .map(|s| s.str().filter(|s| s.len() <= 16 << 10).map(String::from))
                .collect::<Option<_>>()
                .ok_or((400, "'samples' must be shell commands".to_string()))?,
            _ => return super::fail(400, "'samples' must be a list of at most 16 shell commands"),
        };
        let few = |k: &str, min: u64| match b.get(k) {
            J::Null => Ok(None),
            v => v.u64().filter(|v| *v >= min).map(Some).ok_or((400, format!("'{k}' must be at least {min}"))),
        };
        Ok(Rest { samples, memory_mib: few("memory_mib", 16)?, processes: few("max_processes", 8)? })
    }
    pub fn rest_of(&self) -> Result<Rest, Fail> {
        self.rest.clone()
    }
    /// The template's name.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The image to build from.
    pub fn image(&self) -> &str {
        &self.image
    }
    /// The size of the image, MiB.
    pub fn size_mib(&self) -> u64 {
        self.size_mib
    }
    /// Whether the client gave the size.
    pub fn size_given(&self) -> bool {
        self.size_given
    }
    /// User and password for the registry, if given.
    pub fn auth(&self) -> Option<&(String, String)> {
        self.auth.as_ref()
    }
    /// Whether to rebuild even if the template is there.
    pub fn force_rebuild(&self) -> bool {
        self.force_rebuild
    }
}
impl Rest {
    /// The shell commands to try on a copy beforehand.
    pub fn samples(&self) -> &[String] {
        &self.samples
    }
    /// The memory limit, MiB, if given.
    pub fn memory_mib(&self) -> Option<u64> {
        self.memory_mib
    }
    /// The process limit, if given.
    pub fn processes(&self) -> Option<u64> {
        self.processes
    }
}
