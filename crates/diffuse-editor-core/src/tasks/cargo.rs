//! Task steps for the bundled Cargo provider. Process execution remains in the
//! plugin host, under the Cargo permission declared by Rust Support.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};

use super::results::{
    TaskProblem, TaskProblemSeverity, TaskProjectDescription, TaskProjectItem, TaskProjectSection,
    TaskReport, TaskTest, TaskTestStatus,
};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    req: String,
    path: Option<PathBuf>,
    source: Option<String>,
}

pub(crate) fn step(request: &Value, stdout: &str) -> Value {
    let operation = request["op"].as_str().unwrap_or_default();
    if let Some(output) = request.get("output") {
        let next = request["next"].as_str().unwrap_or("report");
        if output["complete"].as_bool() != Some(true) {
            return json!({ "emit": "", "consumed": 0, "next": next });
        }
        let Some(exit) = output["exit"]
            .as_i64()
            .and_then(|code| i32::try_from(code).ok())
        else {
            return json!({ "error": "Cargo returned no exit status." });
        };
        if next == "describe" {
            if exit != 0 {
                let error = output["stderr"].as_str().unwrap_or_default().trim();
                return json!({ "error": if error.is_empty() { "Cargo metadata failed." } else { error } });
            }
            return match serde_json::from_str::<Metadata>(stdout) {
                Ok(metadata) => json!({ "result": describe(metadata) }),
                Err(error) => json!({ "error": format!("Could not read Cargo metadata: {error}") }),
            };
        }
        let tests = (operation == "test").then(|| test_results(request, stdout));
        return json!({ "result": TaskReport { exit, problems: problems(stdout), tests } });
    }

    if operation == "describe" {
        return json!({
            "run": ["metadata", "--format-version=1", "--no-deps", "--color=never"],
            "next": "describe", "timeout": 300,
        });
    }
    let mut arguments: Vec<String> = match operation {
        "build" => vec!["build".into(), "--workspace".into()],
        "test" => {
            let mut arguments = vec!["test".into()];
            if let Some(filter) = request["filter"].as_str() {
                let (group, test) = if filter.contains(" (line ") {
                    (None, filter)
                } else {
                    filter
                        .split_once('/')
                        .map_or((None, filter), |(package, test)| (Some(package), test))
                };
                if test.is_empty() || test.starts_with('-') || test.contains('\0') {
                    return json!({ "error": "Name a Cargo test." });
                }
                if let Some(group) = group {
                    let Some(selection) = test_selection(group) else {
                        return json!({ "error": "Name a Cargo test target." });
                    };
                    arguments.extend(selection);
                }
                arguments.extend([
                    "--message-format=short".into(),
                    "--color=never".into(),
                    "--".into(),
                    "--exact".into(),
                    "--include-ignored".into(),
                    test.into(),
                ]);
                return report_step(arguments);
            }
            arguments.push("--workspace".into());
            arguments.push("--no-fail-fast".into());
            arguments
        }
        "run" => {
            let target = request["target"].as_str().unwrap_or_default();
            let (package, binary) = target
                .split_once('/')
                .map_or((None, target), |(package, binary)| (Some(package), binary));
            if !valid_target(binary) || package.is_some_and(|name| !valid_target(name)) {
                return json!({ "error": "Name a Cargo binary target." });
            }
            let mut arguments = vec!["run".into(), format!("--bin={binary}")];
            if let Some(package) = package {
                arguments.push(format!("--package={package}"));
            }
            arguments
        }
        "clean" => return report_step(vec!["clean".into(), "--color=never".into()]),
        "resolve" => return report_step(vec!["fetch".into(), "--color=never".into()]),
        _ => return json!({ "error": format!("Cargo projects cannot {operation}.") }),
    };
    arguments.extend(["--message-format=short".into(), "--color=never".into()]);
    report_step(arguments)
}

fn report_step(arguments: Vec<String>) -> Value {
    json!({ "run": arguments, "next": "report", "stream": true })
}

fn test_selection(group: &str) -> Option<Vec<String>> {
    let mut fields = group.splitn(3, "::");
    let package = fields.next().filter(|name| valid_target(name))?;
    let mut arguments = vec![format!("--package={package}")];
    match (fields.next(), fields.next()) {
        (None, None) => {}
        (Some("lib"), None) => arguments.push("--lib".into()),
        (Some(kind @ ("bin" | "test" | "example" | "bench")), Some(target))
            if valid_target(target) =>
        {
            arguments.push(format!("--{kind}={target}"));
        }
        _ => return None,
    }
    Some(arguments)
}

fn valid_target(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || matches!(character, '-' | '_' | '.'))
}

fn describe(metadata: Metadata) -> TaskProjectDescription {
    let packages = metadata
        .packages
        .into_iter()
        .filter(|package| metadata.workspace_members.contains(&package.id))
        .collect::<Vec<_>>();
    let name = packages
        .iter()
        .find(|package| package.manifest_path.parent() == Some(&metadata.workspace_root))
        .map(|package| package.name.clone())
        .or_else(|| {
            metadata
                .workspace_root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Cargo Workspace".into());
    let mut members = Vec::new();
    let mut targets = Vec::new();
    let mut dependencies = BTreeSet::new();
    let mut runnables = Vec::new();
    let qualify = packages.len() > 1;
    for package in packages {
        members.push(TaskProjectItem {
            name: package.name.clone(),
            detail: package.version,
        });
        for target in package.targets {
            let name = if qualify {
                format!("{}/{}", package.name, target.name)
            } else {
                target.name
            };
            if target.kind.iter().any(|kind| kind == "bin") {
                runnables.push(name.clone());
            }
            targets.push(TaskProjectItem {
                name,
                detail: target.kind.join(", "),
            });
        }
        for dependency in package.dependencies {
            let detail = dependency
                .path
                .map(|path| path.to_string_lossy().into_owned())
                .or(dependency.source)
                .unwrap_or(dependency.req);
            dependencies.insert((dependency.name, detail));
        }
    }
    runnables.sort();
    runnables.dedup();
    TaskProjectDescription {
        name,
        runnables,
        sections: vec![
            TaskProjectSection {
                title: "Packages".into(),
                items: members,
            },
            TaskProjectSection {
                title: "Targets".into(),
                items: targets,
            },
            TaskProjectSection {
                title: "Dependencies".into(),
                items: dependencies
                    .into_iter()
                    .map(|(name, detail)| TaskProjectItem { name, detail })
                    .collect(),
            },
        ],
    }
}

fn problems(output: &str) -> Vec<TaskProblem> {
    let mut known = BTreeSet::new();
    output
        .lines()
        .filter_map(problem)
        .filter(|problem| known.insert(problem.id()))
        .collect()
}

fn problem(line: &str) -> Option<TaskProblem> {
    line.match_indices(": ").find_map(|(split, _)| {
        let (severity, message) = line[split + 2..].split_once(": ")?;
        let severity = match severity.split_once('[').map_or(severity, |(kind, _)| kind) {
            "error" => TaskProblemSeverity::Error,
            "warning" => TaskProblemSeverity::Warning,
            "note" => TaskProblemSeverity::Note,
            _ => return None,
        };
        let mut location = line[..split].rsplitn(3, ':');
        let column = location.next()?.parse().ok()?;
        let line = location.next()?.parse().ok()?;
        let file = location.next()?.to_owned();
        Some(TaskProblem {
            file,
            line,
            column,
            severity,
            message: message.to_owned(),
        })
    })
}

fn test_results(request: &Value, output: &str) -> Vec<TaskTest> {
    let known = request["known"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let mut results = BTreeMap::<String, TaskTest>::new();
    let mut detail_for = None;
    for line in output.lines() {
        if let Some((name, result)) = line
            .strip_prefix("test ")
            .and_then(|line| line.rsplit_once(" ... "))
        {
            let status = match result.split_ascii_whitespace().next() {
                Some("ok") => TaskTestStatus::Passed,
                Some("FAILED") => TaskTestStatus::Failed,
                Some("ignored") => TaskTestStatus::Skipped,
                _ => continue,
            };
            let id = result_id(name, &known, request["filter"].as_str());
            results.insert(
                id.clone(),
                TaskTest {
                    id,
                    status,
                    message: None,
                },
            );
        }
        if let Some(name) = line.strip_prefix("---- ").and_then(|line| {
            line.strip_suffix(" stdout ----")
                .or_else(|| line.strip_suffix(" stderr ----"))
        }) {
            detail_for = Some(result_id(name, &known, request["filter"].as_str()));
        } else if line == "failures:" || line.starts_with("test result:") {
            detail_for = None;
        } else if !line.trim().is_empty()
            && !line.starts_with("note:")
            && let Some(test) = detail_for.as_ref().and_then(|id| results.get_mut(id))
        {
            let message = test.message.get_or_insert_with(String::new);
            if !message.is_empty() {
                message.push('\n');
            }
            message.push_str(line);
        }
    }
    results.into_values().collect()
}

fn result_id(name: &str, known: &[&str], filter: Option<&str>) -> String {
    let matches = |id: &str| id == name || id.split_once('/').is_some_and(|(_, test)| test == name);
    if let Some(filter) = filter.filter(|id| matches(id)) {
        return filter.to_owned();
    }
    let mut matches = known.iter().copied().filter(|id| matches(id));
    match (matches.next(), matches.next()) {
        (Some(id), None) => id.to_owned(),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_diagnostics_keep_windows_paths_and_deduplicate() {
        let line = r"C:\work\draft: 2\src\lib.rs:12:7: error[E0308]: expected value: got a type";
        let reports = problems(&format!("{line}\n{line}\nwarning: 1 emitted"));
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].file, r"C:\work\draft: 2\src\lib.rs");
        assert_eq!((reports[0].line, reports[0].column), (12, 7));
        assert_eq!(reports[0].severity, TaskProblemSeverity::Error);
        assert_eq!(reports[0].message, "expected value: got a type");
    }

    #[test]
    fn selected_tests_use_their_package_target_and_exact_filter() {
        let plan = step(
            &json!({
                "op": "test",
                "filter": "example::test::integration/fixtures::round_trip",
            }),
            "",
        );
        assert_eq!(
            plan["run"],
            json!([
                "test",
                "--package=example",
                "--test=integration",
                "--message-format=short",
                "--color=never",
                "--",
                "--exact",
                "--include-ignored",
                "fixtures::round_trip",
            ])
        );
        let invalid = step(
            &json!({ "op": "test", "filter": "example::bin::--workspace/test" }),
            "",
        );
        assert!(invalid.get("error").is_some());
    }
}
