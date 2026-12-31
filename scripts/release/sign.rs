//! Private packaging helper. Never linked into Archivist.
use rune_base64::STANDARD;
use rune_update::{
    model::Checksum,
    packaging::manifest::{
        ManifestBuildInput, TargetArtifactInput, build_and_sign_manifest, generate_keypair,
        sha256_reader,
    },
    trust::{self, TargetSigningMeta, verify_signature_strict},
    zeroize::Zeroizing,
};
use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

const APP: &str = "art.1001.archivist";
const ARTIFACT: &str = "archivist";
const CHANNEL: &str = "stable";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn public() -> Result<[u8; 32]> {
    let mut key = [0; 32];
    if STANDARD.decode_slice(env::var("ARCHIVIST_UPDATE_PUBLIC_KEY")?, &mut key)? != 32 {
        return Err("Invalid public key".into());
    }
    Ok(key)
}

fn seed() -> Result<Zeroizing<[u8; 32]>> {
    let text = Zeroizing::new(env::var("ARCHIVIST_UPDATE_SIGNING_KEY")?);
    let mut key = Zeroizing::new([0; 32]);
    if STANDARD.decode_slice(text.trim(), &mut *key).ok() != Some(32)
        || trust::public_key_from_secret(&key) != public()?
    {
        return Err("Signing seed does not match the application public key".into());
    }
    Ok(key)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, path] if cmd == "keygen" => {
            let pair = generate_keypair()?;
            let mut out = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path)?;
            writeln!(out, "{}", pair.secret_key_base64().as_str())?;
            out.sync_all()?;
            println!("{}", pair.public_key_base64());
        }
        [cmd, version, sequence, rest @ ..] if cmd == "manifest" && rest.len() == 12 => {
            let mut targets = Vec::new();
            for [key, file, url] in rest.as_chunks::<3>().0 {
                let (size, checksum) = sha256_reader(&mut File::open(file)?)?;
                targets.push(TargetArtifactInput {
                    target_key: key.clone(),
                    url: url.clone(),
                    size,
                    checksum,
                    patches: vec![],
                });
            }
            let input = ManifestBuildInput {
                app: APP.into(),
                artifact: ARTIFACT.into(),
                channel: CHANNEL.into(),
                sequence: sequence.parse()?,
                version: version.clone(),
                rollout_percent: 100,
                required: false,
                targets,
                notes: Some(io::read_to_string(io::stdin())?),
            };
            println!("{}", build_and_sign_manifest(&input, Some(&*seed()?))?);
        }
        [cmd, version, sequence, target_key, size, hash, signature] if cmd == "verify-target" => {
            let payload = trust::target_signing_message(TargetSigningMeta {
                app: APP,
                artifact: ARTIFACT,
                channel: CHANNEL,
                sequence: sequence.parse()?,
                version,
                target_key,
                size: size.parse()?,
                checksum: Checksum::from_hex_sha256(hash)?,
            })?;
            verify_signature_strict(&[public()?], &payload, signature)?;
        }
        [cmd] if cmd == "sign-checksums" => {
            let bytes = io::read_to_string(io::stdin())?;
            let signature = trust::sign_message(&*seed()?, bytes.as_bytes());
            io::stdout().write_all(&STANDARD.decode(signature)?)?;
        }
        [cmd, signature] if cmd == "verify-checksums" => {
            let mut bytes = vec![];
            io::stdin().read_to_end(&mut bytes)?;
            verify_signature_strict(&[public()?], &bytes, signature)?;
        }
        _ => return Err("Use keygen <new-seed-file> or run release.py".into()),
    }
    Ok(())
}
