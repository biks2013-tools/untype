p="mt.rs.in"
t=open(p,encoding="utf8").read()
def r(a,b,n=1):
    global t
    assert t.count(a)==n,(a,t.count(a)); t=t.replace(a,b)
r('''/// `url.standardizedFileURL`, for''','''/// A path as a Swift file `URL`: its names are decomposed (see
/// `swift_compat::file_system_representation`), so a folder named with a
/// Greek title is written to disk as Swift writes it.
fn file_url(path: &Path) -> PathBuf {
    PathBuf::from(swift_compat::file_system_representation(&swift_compat::path_string(path)))
}

/// `url.appendingPathComponent(component)`.
fn appending(base: &Path, component: &str) -> PathBuf {
    file_url(&swift_compat::appending_path_component(base, component))
}

/// `url.standardizedFileURL`, for''')
i=t.index("    pub fn main_transcript(folder: &Path)")
head,tail=t[:i],t[i:]
tail=tail.replace("swift_compat::appending_path_component(","appending(")
t=head+tail
r("    pub fn main_transcript(folder: &Path) -> PathBuf {\n","    pub fn main_transcript(folder: &Path) -> PathBuf {\n        let folder = &file_url(folder);\n")
r("    pub fn rename(folder: &Path, title: &str) -> anyhow::Result<PathBuf> {\n","    pub fn rename(folder: &Path, title: &str) -> anyhow::Result<PathBuf> {\n        let folder = &file_url(folder);\n")
open(p,"w",encoding="utf8").write(t)
p="/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-core/tests/meeting_transcript_swift_cases.rs"
t=open(p,encoding="utf8").read()
t+='''
/// `fixtures/file_url_decomposition_cases.json`: a name, and the same name
/// after `URL.appendingPathComponent(_:)`.
#[test]
fn file_urls_decompose_names() {
    let cases: Vec<[String; 2]> =
        serde_json::from_str(include_str!("fixtures/file_url_decomposition_cases.json")).unwrap();
    let mut differences = Differences::default();
    for [name, want] in cases {
        let got = untype_core::swift_compat::file_system_representation(&format!("x{name}"));
        differences.check(&name, got, format!("x{want}"));
    }
}
'''
open(p,"w",encoding="utf8").write(t)
