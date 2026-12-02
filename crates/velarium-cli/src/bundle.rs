//! `velarium bundle ...`: key generation, packing, signing and verification.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use velarium_bundle::{
    check_update, pack_dir, sign_bundle_dir, verify_bundle_dir, write_public_key_file,
    write_secret_key_file, AppId, AppOrigin, BundlePath, CapabilityName, Error, PackOptions,
    PublicKey, SecretKey, Timestamp, TrustRoot, UpdateDecision, Version, MAX_KEY_FILE_BYTES,
};

pub const USAGE: &str = "\
Usage:
  velarium bundle keygen --secret-key FILE --public-key FILE
  velarium bundle pack --src DIR --out DIR --app-id ID --version X.Y.Z
                       --origin https://NAME.velarium.localhost --expires TIME
                       [--entry PATH] [--capability NAME]...
  velarium bundle sign --bundle DIR --secret-key FILE
  velarium bundle verify --bundle DIR --app-id ID --public-key FILE...
                         [--threshold N] [--installed DIR] [--now TIME]

TIME is UTC, written YYYY-MM-DDTHH:MM:SSZ. Key files and bundles are never
overwritten. Secret keys are only ever written to the --secret-key file.";

/// A usage error (exit code 2) or a failed operation (exit code 1).
enum Failure {
    Usage(String),
    Failed(String),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Failure {
        Failure::Failed(format!("{e} [{}]", e.code()))
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let result = match args.split_first() {
        Some((cmd, rest)) => match cmd.as_str() {
            "keygen" => keygen(rest),
            "pack" => pack(rest),
            "sign" => sign(rest),
            "verify" => verify(rest),
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => Err(Failure::Usage(format!("unknown bundle command {other:?}"))),
        },
        None => Err(Failure::Usage("missing bundle command".into())),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage(msg)) => {
            eprintln!("error: {msg}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Failed(msg)) => {
            eprintln!("error: {msg}");
            ExitCode::from(1)
        }
    }
}

/// `--name value` options. `repeatable` names may appear more than once.
struct Options(BTreeMap<String, Vec<String>>);

impl Options {
    fn parse(args: &[String], single: &[&str], repeatable: &[&str]) -> Result<Options, Failure> {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let name = arg
                .strip_prefix("--")
                .filter(|n| single.contains(n) || repeatable.contains(n))
                .ok_or_else(|| Failure::Usage(format!("unexpected argument {arg:?}")))?;
            let value = it
                .next()
                .ok_or_else(|| Failure::Usage(format!("--{name} needs a value")))?;
            let values = map.entry(name.to_owned()).or_default();
            if !values.is_empty() && single.contains(&name) {
                return Err(Failure::Usage(format!("--{name} given more than once")));
            }
            values.push(value.clone());
        }
        Ok(Options(map))
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(|v| v[0].as_str())
    }

    fn required(&self, name: &str) -> Result<&str, Failure> {
        self.get(name)
            .ok_or_else(|| Failure::Usage(format!("--{name} is required")))
    }

    fn all(&self, name: &str) -> &[String] {
        self.0.get(name).map(Vec::as_slice).unwrap_or_default()
    }
}

fn field<T>(r: Result<T, Error>) -> Result<T, Failure> {
    r.map_err(|e| Failure::Usage(e.to_string()))
}

fn read_key_file(path: &Path) -> Result<Vec<u8>, Failure> {
    let meta =
        fs::metadata(path).map_err(|e| Failure::Failed(format!("{}: {e}", path.display())))?;
    if meta.len() > MAX_KEY_FILE_BYTES as u64 {
        return Err(Failure::Failed(format!(
            "{}: key file too large",
            path.display()
        )));
    }
    fs::read(path).map_err(|e| Failure::Failed(format!("{}: {e}", path.display())))
}

fn keygen(args: &[String]) -> Result<(), Failure> {
    let opts = Options::parse(args, &["secret-key", "public-key"], &[])?;
    let secret_path = PathBuf::from(opts.required("secret-key")?);
    let public_path = PathBuf::from(opts.required("public-key")?);
    if secret_path == public_path {
        return Err(Failure::Usage(
            "--secret-key and --public-key must differ".into(),
        ));
    }
    for path in [&secret_path, &public_path] {
        if fs::symlink_metadata(path).is_ok() {
            return Err(Error::AlreadyExists(path.display().to_string()).into());
        }
    }
    let key = SecretKey::generate()?;
    write_secret_key_file(&secret_path, &key)?;
    write_public_key_file(&public_path, &key.public_key())?;
    println!("Key id:     {}", key.public_key().id());
    println!(
        "Secret key: {} (keep private; never commit it)",
        secret_path.display()
    );
    println!("Public key: {}", public_path.display());
    Ok(())
}

fn pack(args: &[String]) -> Result<(), Failure> {
    let opts = Options::parse(
        args,
        &[
            "src", "out", "app-id", "version", "origin", "expires", "entry",
        ],
        &["capability"],
    )?;
    let options = PackOptions {
        app_id: field(AppId::parse(opts.required("app-id")?))?,
        version: field(Version::parse(opts.required("version")?))?,
        origin: field(AppOrigin::parse(opts.required("origin")?))?,
        entry: field(BundlePath::parse(opts.get("entry").unwrap_or("index.html")))?,
        expires: field(Timestamp::parse(opts.required("expires")?))?,
        capabilities: opts
            .all("capability")
            .iter()
            .map(|c| field(CapabilityName::parse(c)))
            .collect::<Result<_, _>>()?,
    };
    let out = Path::new(opts.required("out")?);
    let manifest = pack_dir(Path::new(opts.required("src")?), out, options)?;
    println!(
        "Packed {} {} ({} files) into {} (unsigned)",
        manifest.app_id(),
        manifest.version(),
        manifest.files().len(),
        out.display()
    );
    Ok(())
}

fn sign(args: &[String]) -> Result<(), Failure> {
    let opts = Options::parse(args, &["bundle", "secret-key"], &[])?;
    let key = SecretKey::from_file_bytes(&read_key_file(Path::new(opts.required("secret-key")?))?)?;
    let dir = Path::new(opts.required("bundle")?);
    let manifest = sign_bundle_dir(dir, &key)?;
    println!(
        "Signed {} {} with key {}",
        manifest.app_id(),
        manifest.version(),
        key.public_key().id()
    );
    Ok(())
}

fn verify(args: &[String]) -> Result<(), Failure> {
    let opts = Options::parse(
        args,
        &["bundle", "app-id", "threshold", "installed", "now"],
        &["public-key"],
    )?;
    let app_id = field(AppId::parse(opts.required("app-id")?))?;
    let keys = opts
        .all("public-key")
        .iter()
        .map(|p| Ok(PublicKey::from_file_bytes(&read_key_file(Path::new(p))?)?))
        .collect::<Result<Vec<_>, Failure>>()?;
    if keys.is_empty() {
        return Err(Failure::Usage(
            "at least one --public-key is required".into(),
        ));
    }
    let threshold = match opts.get("threshold") {
        None => 1,
        Some(t) => t
            .parse()
            .map_err(|_| Failure::Usage(format!("invalid --threshold {t:?}")))?,
    };
    let trust = field(TrustRoot::new(app_id, keys, threshold))?;
    let now = match opts.get("now") {
        Some(t) => field(Timestamp::parse(t))?,
        None => Timestamp::now()?,
    };
    let installed = match opts.get("installed") {
        Some(dir) => Some(
            verify_bundle_dir(Path::new(dir), &trust)
                .map_err(|e| Failure::Failed(format!("installed bundle: {e} [{}]", e.code())))?,
        ),
        None => None,
    };
    let dir = Path::new(opts.required("bundle")?);
    let manifest = verify_bundle_dir(dir, &trust)?;
    println!(
        "Verified {} {} at {} ({} files, expires {})",
        manifest.app_id(),
        manifest.version(),
        manifest.origin(),
        manifest.files().len(),
        manifest.expires()
    );
    match check_update(installed.as_ref(), &manifest, now)? {
        UpdateDecision::Install { added_capabilities } if added_capabilities.is_empty() => {
            println!("Decision: install");
        }
        UpdateDecision::Install { added_capabilities } => {
            let names: Vec<&str> = added_capabilities.iter().map(|c| c.as_str()).collect();
            println!(
                "Decision: install (requests new capabilities: {})",
                names.join(", ")
            );
        }
        UpdateDecision::UpToDate => println!("Decision: up to date"),
    }
    Ok(())
}
