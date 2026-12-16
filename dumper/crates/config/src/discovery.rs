use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rayon::prelude::*;

use decoder::Decoder;
use install::Archive;
use metadata::model::TypeId;

use crate::client_paths::ClientPaths;
use crate::family::{family_key, rank_root_types};
use crate::numbered_siblings::numbered_siblings;
use crate::path_hints::{PathHints, add_source_paths};
use crate::{COMPANION_SUFFIXES, DATA_FILE_EXTENSION, LAYOUT_SUFFIX, data_path, decode_first};

const SAMPLES_RANKED: usize = 4;

pub struct DiscoveredFiles {
    pub members_by_family: HashMap<String, Vec<String>>,
    pub ranked_by_family: HashMap<String, Vec<TypeId>>,
}

pub struct Discovery<'d, 'a> {
    decoder: &'d Decoder<'a>,
    design_data: &'d Archive,
    client_paths: &'d ClientPaths,
    candidates: &'d [TypeId],
    all_types: &'d [TypeId],
    layout_index: Option<TypeId>,
    found: HashSet<String>,
    members_by_family: HashMap<String, Vec<String>>,
    ranked_by_family: HashMap<String, Vec<TypeId>>,
    samples_by_family: HashMap<String, Vec<String>>,
    known_families: HashSet<String>,
}

impl<'d, 'a> Discovery<'d, 'a> {
    pub fn new(
        decoder: &'d Decoder<'a>,
        design_data: &'d Archive,
        client_paths: &'d ClientPaths,
        candidates: &'d [TypeId],
        all_types: &'d [TypeId],
        layout_index: Option<TypeId>,
    ) -> Self {
        Self {
            decoder,
            design_data,
            client_paths,
            candidates,
            all_types,
            layout_index,
            found: HashSet::new(),
            members_by_family: HashMap::new(),
            ranked_by_family: HashMap::new(),
            samples_by_family: HashMap::new(),
            known_families: HashSet::new(),
        }
    }

    pub fn run(mut self, seeds: Vec<String>, known_files: &[(String, Vec<TypeId>)]) -> Result<DiscoveredFiles> {
        for (path, root_types) in known_files {
            let family = family_key(path);

            self.found.insert(path.clone());
            self.known_families.insert(family.clone());
            self.ranked_by_family
                .entry(family)
                .or_insert_with(|| root_types.clone());
        }

        let mut pending = seeds;
        pending.extend(self.followed_paths(known_files)?);

        while !pending.is_empty() {
            self.follow(pending)?;
            pending = self.guessed_paths();
        }

        Ok(DiscoveredFiles {
            members_by_family: self.members_by_family,
            ranked_by_family: self.ranked_by_family,
        })
    }

    fn follow(&mut self, mut pending: Vec<String>) -> Result<()> {
        loop {
            let new_paths = self.accept(pending);
            if new_paths.is_empty() {
                return Ok(());
            }

            self.rank_grown_families(&new_paths)?;

            let new_files: Vec<(String, Vec<TypeId>)> = new_paths
                .into_iter()
                .map(|path| {
                    let root_types = self.ranked_by_family[&family_key(&path)].clone();

                    (path, root_types)
                })
                .collect();
            pending = self.followed_paths(&new_files)?;
        }
    }

    fn guessed_paths(&self) -> Vec<String> {
        let mut path_numbers = PathHints::default();
        self.found.iter().for_each(|path| path_numbers.add_path_numbers(path));

        let mut guessed = self.client_paths.existing_data_paths(&path_numbers, self.design_data);
        guessed.extend(numbered_siblings(self.found.iter(), self.design_data));
        guessed.retain(|path| !self.found.contains(path));

        guessed
    }

    fn accept(&mut self, pending: Vec<String>) -> Vec<String> {
        let mut new_paths = Vec::new();

        for path in pending {
            for candidate in with_companions(path) {
                if self.found.contains(&candidate) || !self.design_data.contains(&candidate) {
                    continue;
                }

                self.found.insert(candidate.clone());
                self.members_by_family
                    .entry(family_key(&candidate))
                    .or_default()
                    .push(candidate.clone());
                new_paths.push(candidate);
            }
        }

        new_paths
    }

    fn rank_grown_families(&mut self, new_paths: &[String]) -> Result<()> {
        let grown: HashSet<String> = new_paths
            .iter()
            .map(|path| family_key(path))
            .filter(|family| !self.known_families.contains(family))
            .collect();
        let resampled: Vec<(String, Vec<String>)> = grown
            .into_iter()
            .map(|family| {
                let samples = self.largest_members(&family);

                (family, samples)
            })
            .filter(|(family, samples)| self.samples_by_family.get(family) != Some(samples))
            .collect();

        let ranked = resampled
            .into_par_iter()
            .map(|(family, samples)| {
                let root_types = self.rank_family(&family, &samples)?;

                Ok((family, samples, root_types))
            })
            .collect::<Result<Vec<_>>>()?;

        for (family, samples, root_types) in ranked {
            self.samples_by_family.insert(family.clone(), samples);
            self.ranked_by_family.insert(family, root_types);
        }

        Ok(())
    }

    fn largest_members(&self, family: &str) -> Vec<String> {
        let mut members: Vec<&String> = self.members_by_family[family].iter().collect();
        members.sort_by_key(|path| (Reverse(self.design_data.size(path).unwrap_or(0)), path.as_str()));

        members.into_iter().take(SAMPLES_RANKED).cloned().collect()
    }

    fn rank_family(&self, family: &str, sample_paths: &[String]) -> Result<Vec<TypeId>> {
        if let Some(layout_index) = self.layout_index.filter(|_| family.ends_with(LAYOUT_SUFFIX)) {
            return Ok(vec![layout_index]);
        }

        let samples = sample_paths
            .iter()
            .filter_map(|path| self.design_data.read(path).transpose())
            .collect::<Result<Vec<_>>>()?;
        let ranked = rank_root_types(self.decoder, self.candidates, &samples);
        if !ranked.is_empty() {
            return Ok(ranked);
        }

        Ok(rank_root_types(self.decoder, self.all_types, &samples))
    }

    fn followed_paths(&self, files: &[(String, Vec<TypeId>)]) -> Result<Vec<String>> {
        let source_paths = files
            .par_iter()
            .map(|(path, root_types)| self.source_paths_in(path, root_types))
            .try_reduce(HashSet::new, |mut all, more| {
                all.extend(more);
                Ok(all)
            })?;

        Ok(source_paths.iter().map(|source_path| data_path(source_path)).collect())
    }

    fn source_paths_in(&self, path: &str, root_types: &[TypeId]) -> Result<HashSet<String>> {
        let mut source_paths = HashSet::new();
        let Some(bytes) = self.design_data.read(path)? else {
            return Ok(source_paths);
        };

        if let Some((_, value)) = decode_first(self.decoder, &bytes, root_types) {
            add_source_paths(&value, &mut source_paths);
        }

        Ok(source_paths)
    }
}

fn with_companions(path: String) -> Vec<String> {
    let Some(stem) = path.strip_suffix(DATA_FILE_EXTENSION) else {
        return vec![path];
    };

    let mut paths: Vec<String> = COMPANION_SUFFIXES
        .iter()
        .map(|suffix| format!("{stem}{suffix}{DATA_FILE_EXTENSION}"))
        .collect();
    paths.push(path);

    paths
}
