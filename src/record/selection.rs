use super::{Effect, Target, Via, Walk};
use crate::filesystem;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Selection {
    pub globs: Rc<[String]>,
    pub directories: Rc<[String]>,
    pub hidden: bool,
    pub names: Vec<String>,
    pub consumer: Walk,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.globs.is_empty()
    }
}

impl Target {
    pub(crate) fn selected_reads(
        &self,
        mut inspect: impl FnMut(&Target) -> Result<(), crate::CheckError>,
    ) -> Result<(), crate::CheckError> {
        let selection = &self.selection;
        let root = self
            .pattern
            .clone()
            .unwrap_or_else(|| filesystem::literal_glob_root(&self.unresolved));
        let shell_root = self.pattern.as_ref().map(|_| Rc::from(self.pattern_path()));
        let mut read = |glob: &str, via, hidden, walk| {
            let mut target = Target::new(
                filesystem::search_glob(&root, glob),
                Effect::Read,
                walk,
                via,
            );
            target.glob = true;
            target.glob_hidden = hidden;
            target.shell_root.clone_from(&shell_root);
            inspect(&target)
        };
        for name in &selection.names {
            read(name, Via::Narrow, true, selection.consumer)?;
        }
        for glob in selection.globs.iter() {
            read(glob, Via::Filter, selection.hidden, Walk::None)?;
        }
        for directory in selection.directories.iter() {
            for glob in selection.globs.iter() {
                let name = glob.rsplit('/').next().unwrap_or(glob);
                if !name.trim_matches('*').is_empty() {
                    read(
                        &format!("{directory}/**/{name}"),
                        Via::Filter,
                        true,
                        Walk::None,
                    )?;
                }
            }
        }
        Ok(())
    }
}
