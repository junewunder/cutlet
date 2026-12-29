//! Media made while editing in a linked work tree, such as a lane's. Git ignores
//! media, so a commit alone would leave it behind. `keep` copies a file into a
//! folder every work tree of this repository shares, named by its hash, and
//! made.json records the project path and the hash. That small list is committed
//! with edit.json, so whoever has the edit gets exactly the file it was checked with.
use crate::media::*;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

pub const LIST: &str = "made.json";

pub struct Places {
    /// The work tree a command runs in, and the main checkout with the recordings.
    here: PathBuf,
    base: PathBuf,
    store: PathBuf,
    made: BTreeMap<String, String>,
}

fn is_project_media(path: &str) -> bool {
    let parts = Path::new(path).components().collect::<Vec<_>>();
    parts.len() > 1
        && parts[0] == Component::Normal("media".as_ref())
        && parts.iter().all(|p| matches!(p, Component::Normal(_)))
}

impl Places {
    pub fn find() -> Result<Self> {
        let common = root()?;
        let base = common.parent().context("missing main checkout")?;
        let made: BTreeMap<String, String> = match fs::read(LIST) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).with_context(|| format!("reading {LIST}"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        for (path, sha) in &made {
            ensure!(
                is_project_media(path)
                    && sha.len() == 64
                    && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                "{LIST}: expected paths under media/ and SHA-256 hashes, found {path}: {sha}"
            );
        }
        Ok(Self {
            here: std::env::current_dir()?.canonicalize()?,
            base: base.to_owned(),
            store: common.join("cutlet-media"),
            made,
        })
    }

    fn linked(&self) -> bool {
        self.base.canonicalize().ok().as_ref() != Some(&self.here)
    }

    fn stored(&self, path: &Path, sha: &str) -> PathBuf {
        let mut name = self.store.join(sha);
        if let Some(extension) = path.extension() {
            name.set_extension(extension);
        }
        name
    }

    /// Where a path in edit.json is. A file only this work tree has resolves too,
    /// so it can be inspected, but `check` refuses it until it is kept.
    pub fn resolve(&self, path: &Path) -> PathBuf {
        if let Some(sha) = path.to_str().and_then(|p| self.made.get(p)) {
            return self.stored(path, sha);
        }
        let shared = self.base.join(path);
        let own = self.here.join(path);
        if !shared.exists() && own.exists() {
            own
        } else {
            shared
        }
    }

    /// Refuse media that would be missing or different once the edit lands.
    pub fn check<'a>(&self, used: impl Iterator<Item = &'a PathBuf>) -> Result<()> {
        for path in used {
            if let Ok(rest) = path.strip_prefix(&self.store) {
                let name = self
                    .made
                    .iter()
                    .find(|(p, sha)| self.stored(Path::new(p), sha) == *path)
                    .map_or(rest.display().to_string(), |(p, _)| p.clone());
                ensure!(
                    path.is_file(),
                    "{LIST} lists {name}, but this machine has no file with that hash at {}",
                    path.display()
                );
                self.not_a_replacement(&name, path)?;
            } else if self.linked()
                && let Ok(own) = path.strip_prefix(&self.here)
            {
                bail!(
                    "{0} is only in this work tree, so it would not arrive with the edit. Run cutlet keep-media {0}, or start the job keep-media with that target",
                    own.display()
                );
            } else if self.linked()
                && let Ok(own) = path.strip_prefix(&self.base)
                && self.here.join(own).is_file()
            {
                self.not_a_replacement(&own.display().to_string(), &self.here.join(own))?;
            }
        }
        Ok(())
    }

    fn not_a_replacement(&self, name: &str, file: &Path) -> Result<()> {
        let original = self.base.join(name);
        ensure!(
            !original.is_file() || same(&original, file)?,
            "{name} would replace a different file of that name in the main checkout. Give it a new name"
        );
        Ok(())
    }

    fn keep(&mut self, path: &str) -> Result<()> {
        ensure!(
            is_project_media(path),
            "expected a path under media/, such as media/title.mov"
        );
        let file = self.here.join(path);
        let kind = fs::symlink_metadata(&file).with_context(|| path.to_owned())?;
        ensure!(
            kind.is_file() && file.canonicalize()?.starts_with(&self.here),
            "{path} is a link or not a file. Copy the media itself"
        );
        ensure!(
            !probe(&file)?["streams"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "{path} has no picture or sound"
        );
        if !self.linked() {
            println!("{path} is already in the main checkout");
            return Ok(());
        }
        self.not_a_replacement(path, &file)?;
        if self.base.join(path).is_file() {
            println!("{path} is already in the main checkout");
            return Ok(());
        }
        fs::create_dir_all(&self.store)?;
        // Hash the copy, since the session can still write to the original.
        let mut copy = tempfile::NamedTempFile::new_in(&self.store)?;
        std::io::copy(&mut fs::File::open(&file)?, copy.as_file_mut())?;
        let sha = fingerprint(copy.path())?;
        let kept = self.stored(Path::new(path), &sha);
        if !kept.is_file() {
            copy.persist(&kept)?;
        }
        self.made.insert(path.to_owned(), sha);
        save(LIST, &self.made)?;
        println!("Kept {path}. {LIST} lists it, so it lands with edit.json");
        Ok(())
    }
}

fn same(a: &Path, b: &Path) -> Result<bool> {
    Ok(a.metadata()?.len() == b.metadata()?.len() && fingerprint(a)? == fingerprint(b)?)
}

/// The hash a shared copy must have, for whoever reads its bytes anyway.
pub fn expected(path: &Path) -> Result<Option<String>> {
    Ok((path.parent() == Some(&root()?.join("cutlet-media")))
        .then(|| path.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .flatten())
}

pub fn keep(path: &str) -> Result<()> {
    Places::find()?.keep(path)
}

/// Keep what a command just made, when it is project media in a linked work tree.
pub fn keep_output(output: &Path) -> Result<()> {
    let mut places = Places::find()?;
    match output.to_str() {
        Some(path) if places.linked() && is_project_media(path) => places.keep(path),
        _ => Ok(()),
    }
}
