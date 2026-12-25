#!/usr/bin/env python3
"""Create a deterministic synthetic Rust workspace; no repository data is copied."""
from pathlib import Path
import sys
root=Path(sys.argv[1]); components=int(sys.argv[2]); root.mkdir(parents=True,exist_ok=True)
(root/'Cargo.toml').write_text('[package]\nname = "appperf-scale-probe"\nversion = "0.1.0"\nedition = "2024"\n')
domains=['auth','storage','search','daemon','cli']
topics=['authorization and credential rotation validation','native storage segment compaction and record lookup','semantic search routing and ranking','workspace watcher lifecycle and refresh scheduling','command-line parsing and daemon configuration']
files=[]
for i in range(components):
    domain=domains[i%len(domains)]; topic=topics[i%len(topics)]
    p=root/'src'/domain/f'component_{i:05}.rs'; p.parent.mkdir(parents=True,exist_ok=True)
    lines=[f'//! Component {i:05}: {topic}.','use std::collections::HashMap;','',
      f'#[derive(Clone, Debug)] pub struct Record{i:05} {{ pub id: u64, pub label: String, pub enabled: bool }}',
      f'#[derive(Clone, Copy, Debug, Eq, PartialEq)] pub enum State{i:05} {{ Ready, Pending, Failed }}']
    for j in range(8):
        lines.extend([f'/// Resolve {topic} for record {i:05}-{j:02}; preserve audit history and freshness.',
          f'pub fn resolve_{domain}_{i:05}_{j:02}(items: &HashMap<u64, Record{i:05}>, id: u64) -> Option<Record{i:05}> {{',
          '    items.get(&id).filter(|record| record.enabled).cloned()','}',''])
    if i<6: lines.extend([f'/// APPPERF_MODIFY_OLD_{i:03}: retain the old workspace refresh behavior.',
       f'pub fn refresh_before_change_{i:03}() -> &\'static str {{ "APPPERF_MODIFY_OLD_{i:03}" }}',''])
    p.write_text('\n'.join(lines)); files.append(p)
maintenance=root/'src'/'maintenance'; maintenance.mkdir(parents=True,exist_ok=True)
for i in range(6):
    p=maintenance/f'retired_{i:03}.rs'; p.write_text(f'//! APPPERF_DELETE_CANARY_{i:03}: retire obsolete route.\npub fn retired_{i:03}() -> &\'static str {{ "APPPERF_DELETE_CANARY_{i:03}" }}\n'); files.append(p)
print(f'components={components} files={len(files)+1} generated_bytes={sum(p.stat().st_size for p in files)}')
