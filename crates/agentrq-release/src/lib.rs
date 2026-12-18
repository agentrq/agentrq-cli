// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

//! Signs a release of the AgentRQ clients, as agentrqd-release signs
//! agentrqd's, with the same key and in the same format.
//!
//! A client's builds are named `<binary>_<os>_<arch>[.exe]`. `manifest`
//! writes `<binary>.json`, the manifest the client updates itself from: each
//! build's URL, sha256 and size, and an ed25519 signature over them.
//! `verify` checks a manifest against the key built into the binaries, and
//! each build against the manifest, before anything is published.
//!
//! The private key is read from the environment, never from an argument:
//! every user on the machine can read another's arguments in `ps`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use agentrq_cli::args::{Opt, parse};
use agentrq_cli::update::manifest::{Artifact, Manifest, parse_version};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

/// The private key: 64 bytes in hex, as Go's `ed25519.PrivateKey` is.
pub const KEY_ENV: &str = "AGENTRQD_RELEASE_KEY";

/// The public key built into the binaries: 32 bytes in hex.
pub const PUBKEY_ENV: &str = "AGENTRQD_RELEASE_PUBKEY";

/// How to use it.
pub const USAGE: &str = "agentrq-release — sign a release of the AgentRQ clients

  agentrq-release manifest --name <binary> --version <x.y.z> --base-url <url> <dist dir>
  agentrq-release verify   --name <binary> --version <x.y.z> <dist dir>

A binary's builds are named <binary>_<os>_<arch>[.exe], and its manifest
<binary>.json. manifest prints the signed manifest; verify checks the one in
<dist dir> against the public key and the builds beside it.

The private key is read from AGENTRQD_RELEASE_KEY and the public key from
AGENTRQD_RELEASE_PUBKEY. Never pass a key as an argument: that is visible in
ps to every user on the machine.
";

const OPTIONS: &[Opt] = &[
    Opt::value("name", "The binary released"),
    Opt::value("version", "The release's version, x.y.z"),
    Opt::value("base-url", "Where the builds are published, https"),
];

/// Run one command; `env` reads an environment variable.
pub fn run(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let Some((command, rest)) = args.split_first() else {
        return write(out, USAGE);
    };
    match command.as_str() {
        "manifest" => manifest(rest, env, out, err),
        "verify" => verify(rest, env, out),
        "help" | "-h" | "--help" => write(out, USAGE),
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

fn write(out: &mut dyn Write, text: &str) -> Result<(), String> {
    out.write_all(text.as_bytes())
        .map_err(|err| format!("cannot write: {err}"))
}

/// The options and the one directory every command takes.
struct Request {
    name: String,
    version: String,
    base_url: Option<String>,
    dir: String,
}

fn request(args: &[String]) -> Result<Request, String> {
    let parsed = parse(args, OPTIONS)?;
    let [dir] = parsed.positionals.as_slice() else {
        return Err("give exactly one directory of builds".into());
    };
    let name = parsed.value("name").unwrap_or_default().to_owned();
    if !is_binary_name(&name) {
        return Err(format!(
            "--name must be a binary's name, lowercase words joined by hyphens, got {name:?}"
        ));
    }
    let version = parsed.value("version").unwrap_or_default().to_owned();
    if parse_version(&version).is_none() {
        return Err(format!(
            "--version must be x.y.z, without a v, got {version:?}"
        ));
    }
    Ok(Request {
        name,
        version,
        base_url: parsed.value("base-url").map(str::to_owned),
        dir: dir.clone(),
    })
}

/// Lowercase words joined by single hyphens, as agentrqd-release requires.
fn is_binary_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// The platform a build's file name is for, `os/arch`, when it is one of
/// `name`'s builds.
fn platform_of(file: &str, name: &str) -> Option<String> {
    let rest = file.strip_prefix(name)?.strip_prefix('_')?;
    let rest = rest.strip_suffix(".exe").unwrap_or(rest);
    let (os, arch) = rest.split_once('_')?;
    let word = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    (word(os) && word(arch)).then(|| format!("{os}/{arch}"))
}

/// A file's sha256, hex, and its size.
fn hash(path: &Path) -> Result<(String, i64), String> {
    let bytes =
        std::fs::read(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    Ok((hex::encode(Sha256::digest(&bytes)), size))
}

fn manifest(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    let request = request(args)?;
    let base_url = request.base_url.unwrap_or_default();
    if !base_url.starts_with("https://") {
        return Err(format!("--base-url must be https, got {base_url:?}"));
    }
    let base_url = base_url.trim_end_matches('/');
    let key = env(KEY_ENV)
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .ok_or_else(|| format!("{KEY_ENV} is not set: it is agentrqd's release key"))?;
    let key = hex::decode(&key)
        .ok()
        .and_then(|bytes| <[u8; 64]>::try_from(bytes).ok())
        .and_then(|bytes| SigningKey::from_keypair_bytes(&bytes).ok())
        .ok_or_else(|| format!("{KEY_ENV} is not an ed25519 private key"))?;

    let entries = std::fs::read_dir(&request.dir)
        .map_err(|err| format!("cannot read {}: {err}", request.dir))?;
    let mut artifacts = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(platform) = platform_of(&file, &request.name).filter(|_| path.is_file()) else {
            continue;
        };
        let (sha256, size) = hash(&path)?;
        let url = format!("{base_url}/{file}");
        artifacts.insert(platform, Artifact { url, sha256, size });
    }
    if artifacts.is_empty() {
        return Err(format!(
            "no builds named {}_<os>_<arch> in {}",
            request.name, request.dir
        ));
    }
    let platforms = artifacts.keys().cloned().collect::<Vec<_>>().join(", ");
    let mut signed = Manifest {
        version: request.version,
        artifacts: Some(artifacts),
        signature: String::new(),
    };
    signed.signature = hex::encode(key.sign(&signed.signed_bytes()).to_bytes());
    write(out, &format!("{}\n", signed.to_published_json()))?;
    let count = signed.artifacts.as_ref().map_or(0, BTreeMap::len);
    write(
        err,
        &format!(
            "signed {} for {count} platforms: {platforms}\n",
            signed.version
        ),
    )
}

fn verify(
    args: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let request = request(args)?;
    let key = env(PUBKEY_ENV)
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .ok_or_else(|| format!("{PUBKEY_ENV} is not set: it is the key built into the binaries"))?;
    let dir = Path::new(&request.dir);
    let file = dir.join(format!("{}.json", request.name));
    let body = std::fs::read(&file)
        .map_err(|err| format!("no manifest to verify: {}: {err}", file.display()))?;
    let manifest = Manifest::parse(&body)?;
    if manifest.version != request.version {
        return Err(format!(
            "the manifest says {:?}, this release is {:?}",
            manifest.version, request.version
        ));
    }
    manifest.verify(&key).map_err(|err| {
        format!(
            "{err}: no {} built with the key in {PUBKEY_ENV} will install this release",
            request.name
        )
    })?;
    let artifacts = manifest.artifacts.unwrap_or_default();
    if artifacts.is_empty() {
        return Err("the manifest names no builds".into());
    }
    for (platform, artifact) in &artifacts {
        let build = artifact.url.rsplit('/').next().unwrap_or_default();
        let (sha256, size) = hash(&dir.join(build))
            .map_err(|err| format!("{platform}: the manifest names {build}: {err}"))?;
        if sha256 != artifact.sha256 {
            return Err(format!(
                "{platform}: {build} does not match the checksum in the manifest"
            ));
        }
        if artifact.size != 0 && artifact.size != size {
            return Err(format!(
                "{platform}: {build} is {size} bytes, the manifest says {}",
                artifact.size
            ));
        }
    }
    let platforms = artifacts.keys().cloned().collect::<Vec<_>>().join(", ");
    write(
        out,
        &format!(
            "{} verifies against the shipped key, {} platforms: {platforms}\n",
            manifest.version,
            artifacts.len()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The throwaway key pair `agentrqd-release keygen` made for the Go-signed
    /// fixture in agentrq-cli's tests. Nothing was ever signed with it but
    /// that fixture.
    const GO_PRIVATE: &str = "4c0ca320cdce935bd7128db25acd68b05be7d59946a4b758b114ff10416e02c040a530827f316d68cd292290f6fc84fe1963f4df3044b2b958932fbff8eef257";
    const GO_PUBLIC: &str = "40a530827f316d68cd292290f6fc84fe1963f4df3044b2b958932fbff8eef257";
    const GO_SIGNED: &str =
        include_str!("../../agentrq-cli/tests/fixtures/go-signed-agentrq-core.json");
    const BASE: &str = "https://github.com/agentrq/agentrq-cli/releases/download/v1.2.3/";

    /// The builds the fixture was signed over, and files that are not builds.
    fn dist() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (file, bytes) in [
            ("agentrq-core_linux_amd64", &b"linux amd64 build\n"[..]),
            ("agentrq-core_darwin_arm64", b"darwin arm64 build\n"),
            ("agentrq-core_windows_arm64.exe", b"windows arm64 build\r\n"),
            ("agentrq-ws_linux_amd64", b"not ours\n"),
            ("agentrq-core_linux_amd64.sig", b"not a build\n"),
            ("README.md", b"notes\n"),
        ] {
            std::fs::write(dir.path().join(file), bytes).unwrap();
        }
        std::fs::create_dir(dir.path().join("agentrq-core_linux_riscv64")).unwrap();
        dir
    }

    struct Run {
        result: Result<(), String>,
        out: String,
        err: String,
    }

    fn run_with(args: &[&str], env: &[(&str, &str)]) -> Run {
        let env: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let result = run(&args, &|name| env.get(name).cloned(), &mut out, &mut err);
        Run {
            result,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    fn sign(dir: &Path) -> Run {
        let dir = dir.to_str().unwrap();
        run_with(
            &[
                "manifest",
                "--name",
                "agentrq-core",
                "--version",
                "1.2.3",
                "--base-url",
                BASE,
                dir,
            ],
            &[(KEY_ENV, GO_PRIVATE)],
        )
    }

    fn check(dir: &Path, key: &str) -> Run {
        let dir = dir.to_str().unwrap();
        run_with(
            &[
                "verify",
                "--name",
                "agentrq-core",
                "--version",
                "1.2.3",
                dir,
            ],
            &[(PUBKEY_ENV, key)],
        )
    }

    #[test]
    fn signs_byte_for_byte_as_agentrqd_release_does() {
        let dist = dist();
        let signed = sign(dist.path());
        assert_eq!(signed.result, Ok(()));
        assert_eq!(signed.out, GO_SIGNED);
        assert_eq!(
            signed.err,
            "signed 1.2.3 for 3 platforms: darwin/arm64, linux/amd64, windows/arm64\n"
        );
    }

    #[test]
    fn verifies_the_manifest_and_every_build() {
        let dist = dist();
        std::fs::write(dist.path().join("agentrq-core.json"), GO_SIGNED).unwrap();
        let verified = check(dist.path(), GO_PUBLIC);
        assert_eq!(verified.result, Ok(()));
        assert_eq!(
            verified.out,
            "1.2.3 verifies against the shipped key, 3 platforms: darwin/arm64, linux/amd64, windows/arm64\n"
        );

        // Another key: no binary built with it would install the release.
        let other = hex::encode(SigningKey::from_bytes(&[9; 32]).verifying_key().as_bytes());
        assert_eq!(
            check(dist.path(), &other).result,
            Err(format!(
                "the release manifest's signature does not verify: no agentrq-core built with the key in {PUBKEY_ENV} will install this release"
            ))
        );

        // A build changed after signing.
        std::fs::write(dist.path().join("agentrq-core_linux_amd64"), "tampered\n").unwrap();
        assert_eq!(
            check(dist.path(), GO_PUBLIC).result,
            Err(
                "linux/amd64: agentrq-core_linux_amd64 does not match the checksum in the manifest"
                    .into()
            )
        );

        // A build missing.
        std::fs::remove_file(dist.path().join("agentrq-core_linux_amd64")).unwrap();
        let missing = check(dist.path(), GO_PUBLIC).result.unwrap_err();
        assert!(
            missing.starts_with(
                "linux/amd64: the manifest names agentrq-core_linux_amd64: cannot read "
            ),
            "{missing}"
        );
    }

    #[test]
    fn a_size_the_build_does_not_have_is_refused() {
        let dist = dist();
        let key = SigningKey::from_bytes(&[3; 32]);
        let (sha256, _) = hash(&dist.path().join("agentrq-core_linux_amd64")).unwrap();
        let mut manifest = Manifest {
            version: "1.2.3".into(),
            artifacts: Some(BTreeMap::from([(
                "linux/amd64".to_owned(),
                Artifact {
                    url: format!("{BASE}agentrq-core_linux_amd64"),
                    sha256,
                    size: 99,
                },
            )])),
            signature: String::new(),
        };
        manifest.signature = hex::encode(key.sign(&manifest.signed_bytes()).to_bytes());
        std::fs::write(
            dist.path().join("agentrq-core.json"),
            manifest.to_published_json(),
        )
        .unwrap();
        let public = hex::encode(key.verifying_key().as_bytes());
        assert_eq!(
            check(dist.path(), &public).result,
            Err("linux/amd64: agentrq-core_linux_amd64 is 18 bytes, the manifest says 99".into())
        );

        manifest.artifacts = Some(BTreeMap::new());
        manifest.signature = hex::encode(key.sign(&manifest.signed_bytes()).to_bytes());
        std::fs::write(
            dist.path().join("agentrq-core.json"),
            manifest.to_published_json(),
        )
        .unwrap();
        assert_eq!(
            check(dist.path(), &public).result,
            Err("the manifest names no builds".into())
        );
    }

    #[test]
    fn verify_refuses_what_it_cannot_check() {
        let dist = dist();
        let dir = dist.path().to_str().unwrap();
        let verify = |version: &str, env: &[(&str, &str)]| {
            run_with(
                &[
                    "verify",
                    "--name",
                    "agentrq-core",
                    "--version",
                    version,
                    dir,
                ],
                env,
            )
            .result
            .unwrap_err()
        };
        assert_eq!(
            verify("1.2.3", &[]),
            format!("{PUBKEY_ENV} is not set: it is the key built into the binaries")
        );
        assert!(verify("1.2.3", &[(PUBKEY_ENV, GO_PUBLIC)]).starts_with("no manifest to verify: "),);
        std::fs::write(dist.path().join("agentrq-core.json"), "{").unwrap();
        assert!(
            verify("1.2.3", &[(PUBKEY_ENV, GO_PUBLIC)])
                .starts_with("the release manifest is not valid JSON")
        );
        std::fs::write(dist.path().join("agentrq-core.json"), GO_SIGNED).unwrap();
        assert_eq!(
            verify("1.2.4", &[(PUBKEY_ENV, GO_PUBLIC)]),
            "the manifest says \"1.2.3\", this release is \"1.2.4\""
        );
    }

    fn args(owned: &[String]) -> Vec<&str> {
        owned.iter().map(String::as_str).collect()
    }

    #[test]
    fn manifest_refuses_what_it_cannot_sign() {
        let dist = dist();
        let dir = dist.path().to_str().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let fail = |args: &[&str], key: Option<&str>| {
            let env: Vec<(&str, &str)> = key.map(|key| (KEY_ENV, key)).into_iter().collect();
            run_with(args, &env).result.unwrap_err()
        };
        let sign = |name: &str, version: &str, base: &str, dir: &str| {
            vec![
                "manifest",
                "--name",
                name,
                "--version",
                version,
                "--base-url",
                base,
                dir,
            ]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        };
        let ok = sign("agentrq-core", "1.2.3", BASE, dir);
        assert_eq!(
            fail(&args(&ok), None),
            format!("{KEY_ENV} is not set: it is agentrqd's release key")
        );
        assert_eq!(
            fail(&args(&ok), Some("  ")),
            format!("{KEY_ENV} is not set: it is agentrqd's release key")
        );
        assert_eq!(
            fail(&args(&ok), Some("abc")),
            format!("{KEY_ENV} is not an ed25519 private key")
        );
        // The two halves of a key pair that do not belong together.
        let mismatched = format!("{}{}", &GO_PRIVATE[..64], "00".repeat(32));
        assert_eq!(
            fail(&args(&ok), Some(&mismatched)),
            format!("{KEY_ENV} is not an ed25519 private key")
        );
        assert_eq!(
            fail(
                &args(&sign("agentrq-core", "1.2.3", "http://x", dir)),
                Some(GO_PRIVATE)
            ),
            "--base-url must be https, got \"http://x\""
        );
        assert_eq!(
            fail(
                &[
                    "manifest",
                    "--name",
                    "agentrq-core",
                    "--version",
                    "1.2.3",
                    dir
                ],
                Some(GO_PRIVATE)
            ),
            "--base-url must be https, got \"\""
        );
        for bad in ["", "Agentrq", "agentrq--core", "agentrq-", "agentrq_core"] {
            assert_eq!(
                fail(&args(&sign(bad, "1.2.3", BASE, dir)), Some(GO_PRIVATE)),
                format!(
                    "--name must be a binary's name, lowercase words joined by hyphens, got {bad:?}"
                )
            );
        }
        assert_eq!(
            fail(
                &args(&sign("agentrq-core", "v1.2.3", BASE, dir)),
                Some(GO_PRIVATE)
            ),
            "--version must be x.y.z, without a v, got \"v1.2.3\""
        );
        assert_eq!(
            fail(&["manifest", "--name", "agentrq-core"], Some(GO_PRIVATE)),
            "give exactly one directory of builds"
        );
        assert!(
            fail(&["manifest", "--bogus"], Some(GO_PRIVATE))
                .starts_with("Unknown option '--bogus'")
        );
        let nothing = empty.path().to_str().unwrap();
        assert_eq!(
            fail(
                &args(&sign("agentrq-core", "1.2.3", BASE, nothing)),
                Some(GO_PRIVATE)
            ),
            format!("no builds named agentrq-core_<os>_<arch> in {nothing}")
        );
        let gone = empty.path().join("gone");
        let gone = gone.to_str().unwrap();
        assert!(
            fail(
                &args(&sign("agentrq-core", "1.2.3", BASE, gone)),
                Some(GO_PRIVATE)
            )
            .starts_with(&format!("cannot read {gone}: "))
        );
    }

    #[test]
    fn names_a_build_s_platform_as_agentrqd_release_does() {
        assert_eq!(
            platform_of("agentrq-ws_linux_amd64", "agentrq-ws").as_deref(),
            Some("linux/amd64")
        );
        assert_eq!(
            platform_of("agentrq-ws_windows_arm64.exe", "agentrq-ws").as_deref(),
            Some("windows/arm64")
        );
        for file in [
            "agentrq-ws",
            "agentrq-wsx_linux_amd64",
            "agentrq-ws_linux",
            "agentrq-ws_linux_amd64_v2",
            "agentrq-ws_Linux_amd64",
            "agentrq-ws__amd64",
            "agentrq-ws_linux_",
            "agentrq-ws.json",
        ] {
            assert_eq!(platform_of(file, "agentrq-ws"), None, "{file}");
        }
    }

    #[test]
    fn prints_its_usage() {
        for args in [&[][..], &["help"], &["--help"], &["-h"]] {
            let run = run_with(args, &[]);
            assert_eq!(run.result, Ok(()));
            assert_eq!(run.out, USAGE);
        }
        assert_eq!(
            run_with(&["sign"], &[]).result,
            Err(format!("unknown command \"sign\"\n\n{USAGE}"))
        );
    }

    #[test]
    fn a_failed_write_is_an_error() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert_eq!(write(&mut Closed, "x"), Err("cannot write: closed".into()));
        assert_eq!(Closed.flush().ok(), Some(()));
    }
}
