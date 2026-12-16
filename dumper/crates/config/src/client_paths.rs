use rayon::prelude::*;

use decoder::Program;
use install::Archive;

use crate::path_hints::PathHints;
use crate::{CONFIG_FOLDER, SOURCE_EXTENSION, data_path};

const FIRST_PLACEHOLDER: &str = "{0}";
const SECOND_PLACEHOLDER: &str = "{1}";
const ID_PREFIX_END: char = '_';

#[derive(Default)]
pub struct ClientPaths {
    whole_paths: Vec<String>,
    one_id_templates: Vec<String>,
    two_id_templates: Vec<String>,
    id_prefixes: Vec<String>,
}

impl ClientPaths {
    pub fn find(program: &Program) -> Self {
        let mut paths = Self::default();

        for literal in program
            .usages
            .string_literals()
            .filter(|literal| literal.starts_with(CONFIG_FOLDER))
        {
            paths.add(literal);
        }

        paths
    }

    fn add(&mut self, literal: &str) {
        let has_first = literal.contains(FIRST_PLACEHOLDER);
        let has_second = literal.contains(SECOND_PLACEHOLDER);

        let paths = match (has_first, has_second) {
            (true, true) => &mut self.two_id_templates,
            (true, false) => &mut self.one_id_templates,
            (false, false) if literal.ends_with(ID_PREFIX_END) => &mut self.id_prefixes,
            (false, false) => &mut self.whole_paths,
            (false, true) => return,
        };

        paths.push(literal.to_owned());
    }

    pub fn existing_data_paths(&self, hints: &PathHints, design_data: &Archive) -> Vec<String> {
        let ids: Vec<u64> = hints.ids.iter().copied().collect();
        let id_pairs: Vec<(u64, u64)> = hints.id_pairs.iter().copied().collect();

        let whole = self.whole_paths.iter().map(|path| data_path(path));
        let one_id = self.one_id_templates.iter().flat_map(|template| {
            ids.par_iter()
                .map(|id| data_path(&template.replace(FIRST_PLACEHOLDER, &id.to_string())))
                .filter(|path| design_data.contains(path))
                .collect::<Vec<_>>()
        });
        let two_id = self.two_id_templates.iter().flat_map(|template| {
            id_pairs
                .par_iter()
                .map(|(first, second)| {
                    data_path(
                        &template
                            .replace(FIRST_PLACEHOLDER, &first.to_string())
                            .replace(SECOND_PLACEHOLDER, &second.to_string()),
                    )
                })
                .filter(|path| design_data.contains(path))
                .collect::<Vec<_>>()
        });
        let prefixed = self.id_prefixes.iter().flat_map(|prefix| {
            ids.par_iter()
                .map(|id| data_path(&format!("{prefix}{id}{SOURCE_EXTENSION}")))
                .filter(|path| design_data.contains(path))
                .collect::<Vec<_>>()
        });

        whole
            .chain(one_id)
            .chain(two_id)
            .chain(prefixed)
            .filter(|path| design_data.contains(path))
            .collect()
    }
}
