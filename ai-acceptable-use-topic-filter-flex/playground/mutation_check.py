"""Mutation checks for the central catalogue: each mutation must make `cargo test --lib` fail (KILLED). Run: python3 playground/mutation_check.py"""
import subprocess,os,sys,json
R=os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)),'..'))
env=dict(os.environ,PATH=os.path.expanduser('~/.cargo/bin')+':'+os.environ['PATH'])
M=[
("never-weaken action","central.rs","        let action = if l.action.rank() > r.action.rank() {\n            l.action\n        } else {\n            r.action\n        };","        let action = l.action;"),
("local exceptTerms ignored","central.rs","            except_terms: r.except_terms.clone(),\n        });","            except_terms: l.except_terms.clone(),\n        });"),
("terms union","central.rs","terms: union_terms(&r.terms, &l.terms),","terms: r.terms.clone(),"),
("remote label wins","central.rs","            label: r.label.clone(),\n            description: r.description.clone(),\n            action,","            label: l.label.clone(),\n            description: l.description.clone(),\n            action,"),
("scope widen only","central.rs","let scope = if l.scope == r.scope {\n            r.scope\n        } else {\n            Scope::Both\n        };","let scope = l.scope;"),
("never-empty guard","central.rs","    if topics_in.len() < min_topics {","    if false && topics_in.len() < min_topics {"),
("anti-rollback","central.rs","            if remote.sequence < last {","            if false && remote.sequence < last {"),
("size cap bytes","central.rs","    if bytes.len() > MAX_BYTES {\n        return Err(Reject::TooLarge(bytes.len()));","    if false {\n        return Err(Reject::TooLarge(bytes.len()));"),
("topic cap","central.rs","    if topics_in.len() > MAX_TOPICS {","    if false {"),
("term total cap","central.rs","        if total > MAX_TERMS {","        if false && total > MAX_TERMS {"),
("term length cap","central.rs",".any(|x| x.chars().count() > MAX_TERM_CHARS)",".any(|x| x.chars().count() > MAX_TERM_CHARS * 100)"),
("unchanged hash","central.rs","        if self.last_hash == Some(hash) {","        if false && self.last_hash == Some(hash) {"),
("rejected keeps last good (hash overwritten)","central.rs","            Err(r) => return self.reject(r, now),\n        };\n        if bytes.len()","            Err(r) => { self.last_hash = None; self.topic_ids.clear(); return self.reject(r, now) },\n        };\n        if bytes.len()"),
("reject log dedupe","central.rs","Some((prev, at)) if *prev == reason && now - at < REJECT_RELOG_SECONDS => vec![],","Some((prev, at)) if false && *prev == reason && now - at < REJECT_RELOG_SECONDS => vec![],"),
("stale line","central.rs","        if age <= max_stale_s {\n            return None;","        if true {\n            return None;"),
("catalogue_loaded log","central.rs","let mut log = vec![line_loaded(&loaded)];","let mut log: Vec<String> = vec![];"),
("evidence label","central.rs",'format!("{}+local:{local_version}", remote.unwrap_or("remote:none"))','format!("{local_version}")'),
("https check","central.rs","scheme.eq_ignore_ascii_case(\"https\")\n        ||","true ||"),
("path join","central.rs","format!(\"{}{}\", base.trim_end_matches('/'), catalogue_path)","catalogue_path.to_string()"),
("startup closed","lib.rs","    if s.pending && s.closed_startup {\n        let proto","    if false && s.pending && s.closed_startup {\n        let proto"),
("pending flag","lib.rs","        if s.pending && !s.closed_startup {\n            h.set_header(FLAG_HEADER, CATALOGUE_PENDING);","        if false {\n            h.set_header(FLAG_HEADER, CATALOGUE_PENDING);"),
("config-error header (response)","lib.rs","        if !s.config_errors.is_empty() {\n            h.set_header(CONFIG_ERROR_HEADER","        if false {\n            h.set_header(CONFIG_ERROR_HEADER"),
("config_invalid log","lib.rs",'"event":"config_invalid"','"event":"cfg"'),
("empty classifierProtocols default","settings.rs",".filter(|l| !l.is_empty())",""),
("auth header sent","lib.rs","headers.push((\"authorization\", a));\n    }\n    match client","let _ = a;\n    }\n    match client"),
("swap on load","lib.rs","*live.borrow_mut() = Rc::new(new);","let _ = new;"),
("merge warning lines","central.rs","log.extend(loaded.warnings.iter().map(line_merge_warning));","")
]
res=[]
for name,f,old,new in M:
    p=f'{R}/src/{f}'
    src=open(p).read()
    if src.count(old)!=1:
        res.append((name,'NOT-APPLIED',src.count(old)));print(res[-1]);continue
    open(p,'w').write(src.replace(old,new))
    try:
        r=subprocess.run(['rustup','run','1.89.0','cargo','test','--lib'],cwd=R,env=env,capture_output=True,text=True)
        out=r.stdout+r.stderr
        failed=[l.split()[1] for l in out.splitlines() if l.startswith('test ') and l.endswith('FAILED')]
        status='KILLED' if (r.returncode!=0) else 'SURVIVED'
        res.append((name,status,failed[:4]))
    finally:
        open(p,'w').write(src)
    print(res[-1],flush=True)
json.dump(res,open(os.path.join(R,'playground','mutation-result.json'),'w'),indent=1)
