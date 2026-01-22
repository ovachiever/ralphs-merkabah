use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Child};
use std::thread;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "merkabah")]
#[command(about = "Ralph's Merkabah - Wheels within wheels parallel task execution", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Task {
    id: String,
    priority: i32,
    desc: String,
    #[serde(default)]
    verify: Vec<String>,
    #[serde(default)]
    scope: Vec<String>,
    #[serde(default)]
    deps: Vec<String>,
    status: TaskStatus,
    #[serde(default)]
    assigned_to: Option<String>,
    #[serde(default)]
    retries: usize,
    max_retries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum TaskStatus {
    Pending,
    Assigned,
    Done,
    Blocked,
    Failed,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize .merkabah/ directory structure
    Init,

    /// Start swarm hub with N workers
    Swarm {
        /// Number of workers to spawn
        #[arg(long, default_value_t = 4)]
        workers: usize,

        /// Maximum iterations per worker
        #[arg(long, default_value_t = 10)]
        max_worker_iters: usize,

        /// Maximum retries for failed tasks
        #[arg(long, default_value_t = 3)]
        max_retries: usize,

        /// Polling interval in milliseconds
        #[arg(long, default_value_t = 1000)]
        poll_ms: u64,

        /// Show timing information
        #[arg(long, default_value_t = false)]
        time: bool,

        /// Agent command to run (everything after --)
        #[arg(last = true)]
        agent_cmd: Vec<String>,
    },

    /// Internal worker process (spawned by hub)
    Worker {
        /// Worker ID
        #[arg(long)]
        id: String,

        /// Task ID to execute
        #[arg(long)]
        task_id: String,

        /// Maximum iterations for this worker
        #[arg(long)]
        max_iters: usize,

        /// Agent command to run
        #[arg(last = true)]
        agent_cmd: Vec<String>,
    },
}

const WORKER_PROMPT_TEMPLATE: &str = r#"# Worker Prompt

You are a Merkabah worker - a wheel within wheels. You have ONE task to complete.

## Your Task
Read .merkabah-worker/WORK.md for your specific task assignment.

## Instructions
1. Implement the task described in WORK.md
2. Run the verify commands to confirm your work
3. Commit your changes: `git add -A && git commit -m "task_id: description"`
4. Output `<promise>COMPLETE</promise>` when done

## Rules
- ONE task only - do not work on other tasks
- Commit your work before outputting COMPLETE
- Ensure all verify commands pass
- If blocked, output `<promise>BLOCKED:reason</promise>`
"#;

const WORKER_SPIRIT_TEMPLATE: &str = r#"# Worker Spirit

Focus. Execute. Complete.
"#;

fn init_merkabah() -> std::io::Result<()> {
    let base = Path::new(".merkabah");

    // Create main directory
    fs::create_dir_all(base)?;

    // Create TASKS.json with empty array
    let mut tasks_file = fs::File::create(base.join("TASKS.json"))?;
    tasks_file.write_all(b"[]")?;

    // Create HUB.log
    fs::File::create(base.join("HUB.log"))?;

    // Create CHECKS files
    fs::File::create(base.join("CHECKS_WORKER.txt"))?;
    fs::File::create(base.join("CHECKS_HUB.txt"))?;

    // Create templates directory
    let templates = base.join("templates");
    fs::create_dir_all(&templates)?;

    // Create WORKER_PROMPT.md
    let mut prompt = fs::File::create(templates.join("WORKER_PROMPT.md"))?;
    prompt.write_all(WORKER_PROMPT_TEMPLATE.as_bytes())?;

    // Create WORKER_SPIRIT.md
    let mut spirit = fs::File::create(templates.join("WORKER_SPIRIT.md"))?;
    spirit.write_all(WORKER_SPIRIT_TEMPLATE.as_bytes())?;

    // Create workers directory
    fs::create_dir_all(base.join("workers"))?;

    Ok(())
}

fn load_tasks() -> Result<Vec<Task>, Box<dyn std::error::Error>> {
    let path = Path::new(".merkabah/TASKS.json");
    let content = fs::read_to_string(path)?;
    let tasks: Vec<Task> = serde_json::from_str(&content)?;
    Ok(tasks)
}

fn get_ready_tasks(tasks: &[Task]) -> Vec<Task> {
    let done_ids: std::collections::HashSet<&String> = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .map(|t| &t.id)
        .collect();

    let failed_ids: std::collections::HashSet<&String> = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Failed)
        .map(|t| &t.id)
        .collect();

    tasks
        .iter()
        .filter(|t| {
            let has_failed_deps = t.deps.iter().any(|dep| failed_ids.contains(dep));
            if has_failed_deps {
                return false;
            }

            t.status == TaskStatus::Pending
                && t.deps.iter().all(|dep| done_ids.contains(dep))
        })
        .cloned()
        .collect()
}

fn scopes_overlap(scope1: &[String], scope2: &[String]) -> bool {
    if scope1.is_empty() || scope2.is_empty() {
        return true;
    }

    for s1 in scope1 {
        for s2 in scope2 {
            if path_overlaps(s1, s2) {
                return true;
            }
        }
    }
    false
}

fn path_overlaps(p1: &str, p2: &str) -> bool {
    let p1 = p1.trim_end_matches('/');
    let p2 = p2.trim_end_matches('/');
    p1.starts_with(p2) || p2.starts_with(p1)
}

fn create_worker_clone(worker_id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let workers_dir = Path::new(".merkabah/workers");
    fs::create_dir_all(workers_dir)?;

    let worker_path = workers_dir.join(worker_id);

    if worker_path.exists() {
        fs::remove_dir_all(&worker_path)?;
    }

    let repo_path = std::env::current_dir()?;

    let output = Command::new("git")
        .args(["clone", repo_path.to_str().unwrap(), worker_path.to_str().unwrap()])
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "git clone failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    Ok(())
}

fn setup_sparse_checkout(worker_path: &Path, scope: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if scope.is_empty() {
        return Ok(());
    }

    let output = Command::new("git")
        .args(["sparse-checkout", "init", "--cone"])
        .current_dir(worker_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "git sparse-checkout init failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let output = Command::new("git")
        .args(["sparse-checkout", "set"])
        .args(scope)
        .current_dir(worker_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "git sparse-checkout set failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    Ok(())
}

fn is_tree_clean(worker_path: &Path) -> Result<bool, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["diff", "--quiet"])
        .current_dir(worker_path)
        .output()?;

    if !output.status.success() {
        return Ok(false);
    }

    let output = Command::new("git")
        .args(["diff", "--cached", "--quiet"])
        .current_dir(worker_path)
        .output()?;

    Ok(output.status.success())
}

fn get_head_sha(worker_path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(worker_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "git rev-parse failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn get_changed_files(worker_path: &Path, base_sha: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["diff", "--name-only", base_sha, "HEAD"])
        .current_dir(worker_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "git diff failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let files = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .collect();

    Ok(files)
}

fn check_needs_split(changed_files: &[String], scope: &[String]) -> bool {
    if scope.is_empty() {
        return false;
    }

    for file in changed_files {
        let mut in_scope = false;
        for scope_path in scope {
            let scope_prefix = scope_path.trim_end_matches('/');
            if file.starts_with(scope_prefix) {
                in_scope = true;
                break;
            }
        }
        if !in_scope {
            return true;
        }
    }

    false
}

#[derive(Serialize, Deserialize)]
struct WorkerResult {
    task_id: String,
    status: String,
    iterations: usize,
    message: String,
    head_sha: String,
    changed_files: Vec<String>,
    needs_split: bool,
}

struct WorkerAssignment {
    worker_id: String,
    task: Task,
    #[allow(dead_code)]
    process: Child,
}

fn save_tasks(tasks: &[Task]) -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(".merkabah/TASKS.json");
    let json = serde_json::to_string_pretty(tasks)?;
    fs::write(path, json)?;
    Ok(())
}

fn integrate_worker_result(
    assignment: &WorkerAssignment,
    result: &WorkerResult,
) -> Result<(), Box<dyn std::error::Error>> {
    let worker_path = Path::new(".merkabah/workers").join(&assignment.worker_id);

    if result.status != "complete" {
        return Err(format!("Task did not complete: {}", result.message).into());
    }

    if result.needs_split {
        return Err("Task modified files outside its scope. Reject integration.".into());
    }

    for file in &result.changed_files {
        if !assignment.task.scope.is_empty() {
            let mut in_scope = false;
            for scope_path in &assignment.task.scope {
                let scope_prefix = scope_path.trim_end_matches('/');
                if file.starts_with(scope_prefix) {
                    in_scope = true;
                    break;
                }
            }
            if !in_scope {
                return Err(format!(
                    "File {} is out-of-scope. Allowed: {:?}",
                    file, assignment.task.scope
                ).into());
            }
        }
    }

    let hub_path = std::env::current_dir()?;

    let remote_name = format!("worker-{}", assignment.worker_id);
    let _ = Command::new("git")
        .args(["remote", "remove", &remote_name])
        .current_dir(&hub_path)
        .output();

    let output = Command::new("git")
        .args(["remote", "add", &remote_name, worker_path.to_str().unwrap()])
        .current_dir(&hub_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "Failed to add worker remote: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let output = Command::new("git")
        .args(["fetch", &remote_name])
        .current_dir(&hub_path)
        .output()?;

    if !output.status.success() {
        return Err(format!(
            "Failed to fetch from worker: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let merge_ref = format!("{}/HEAD", remote_name);
    let output = Command::new("git")
        .args(["merge", "--squash", &merge_ref])
        .current_dir(&hub_path)
        .output()?;

    if !output.status.success() {
        let _ = Command::new("git")
            .args(["remote", "remove", &remote_name])
            .current_dir(&hub_path)
            .output();
        return Err(format!(
            "Squash merge failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let checks_hub = Path::new(".merkabah/CHECKS_HUB.txt");
    if let Err(e) = run_checks(checks_hub, &hub_path) {
        let _ = Command::new("git")
            .args(["remote", "remove", &remote_name])
            .current_dir(&hub_path)
            .output();
        return Err(format!("Hub checks failed: {}", e).into());
    }

    // Check if there are any staged changes to commit
    let status_output = Command::new("git")
        .args(["diff", "--cached", "--quiet"])
        .current_dir(&hub_path)
        .output()?;

    if status_output.status.success() {
        // No staged changes - task may already be integrated
        // Clean up and return success (idempotent)
        let _ = Command::new("git")
            .args(["remote", "remove", &remote_name])
            .current_dir(&hub_path)
            .output();
        println!("[Hub] No new changes to commit - task already integrated");
        return Ok(());
    }

    let commit_msg = format!("{}: {}", assignment.task.id, assignment.task.desc);
    let output = Command::new("git")
        .args(["commit", "-m", &commit_msg])
        .current_dir(&hub_path)
        .output()?;

    if !output.status.success() {
        let _ = Command::new("git")
            .args(["remote", "remove", &remote_name])
            .current_dir(&hub_path)
            .output();
        return Err(format!(
            "Commit failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ).into());
    }

    let _ = Command::new("git")
        .args(["remote", "remove", &remote_name])
        .current_dir(&hub_path)
        .output();

    let log_entry = format!(
        "[{}] Task {} integrated: {} (worker: {}, files: {})\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        assignment.task.id,
        assignment.task.desc,
        assignment.worker_id,
        result.changed_files.len()
    );
    let log_path = Path::new(".merkabah/HUB.log");
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?
        .write_all(log_entry.as_bytes())?;

    Ok(())
}

fn run_swarm(
    num_workers: usize,
    max_worker_iters: usize,
    _max_retries: usize,
    poll_ms: u64,
    agent_cmd: &[String],
    show_time: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let start_time = std::time::Instant::now();
    
    println!("[Hub] Starting swarm with {} workers", num_workers);
    println!("[Hub] Poll interval: {}ms", poll_ms);
    println!("[Hub] Agent command: {:?}", agent_cmd);
    if show_time {
        println!("[Hub] Start time: {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }

    let mut active_workers: Vec<WorkerAssignment> = Vec::new();
    let mut worker_counter = 0;

    loop {
        let mut tasks = load_tasks()?;

        let mut completed_indices = Vec::new();
        for (idx, assignment) in active_workers.iter().enumerate() {
            let result_path = Path::new(".merkabah/workers")
                .join(&assignment.worker_id)
                .join("result.json");

            if result_path.exists() {
                completed_indices.push(idx);
            }
        }

        for idx in completed_indices.into_iter().rev() {
            let assignment = active_workers.remove(idx);
            println!("[Hub] Worker {} completed task {}", assignment.worker_id, assignment.task.id);

            let result_path = Path::new(".merkabah/workers")
                .join(&assignment.worker_id)
                .join("result.json");

            let result_content = fs::read_to_string(&result_path)?;
            let result: WorkerResult = serde_json::from_str(&result_content)?;

            match integrate_worker_result(&assignment, &result) {
                Ok(_) => {
                    println!("[Hub] Successfully integrated task {}", assignment.task.id);
                    if let Some(task) = tasks.iter_mut().find(|t| t.id == assignment.task.id) {
                        task.status = TaskStatus::Done;
                        task.assigned_to = None;
                    }
                }
                Err(e) => {
                    eprintln!("[Hub] Integration failed for task {}: {}", assignment.task.id, e);
                    if let Some(task) = tasks.iter_mut().find(|t| t.id == assignment.task.id) {
                        task.retries += 1;
                        task.assigned_to = None;

                        if task.retries >= task.max_retries {
                            println!("[Hub] Task {} exceeded max retries ({}), marking as Failed",
                                task.id, task.max_retries);
                            task.status = TaskStatus::Failed;
                        } else {
                            println!("[Hub] Task {} failed (retry {}/{}), returning to Pending",
                                task.id, task.retries, task.max_retries);
                            task.status = TaskStatus::Pending;
                        }
                    }
                }
            }
            save_tasks(&tasks)?;
        }

        let all_done = tasks.iter().all(|t| t.status == TaskStatus::Done);
        if all_done && active_workers.is_empty() {
            println!("[Hub] All tasks complete, running final hub checks...");

            let checks_hub = Path::new(".merkabah/CHECKS_HUB.txt");
            match run_checks(checks_hub, &std::env::current_dir()?) {
                Ok(_) => {
                    println!("[Hub] All checks passed");
                    if show_time {
                        let elapsed = start_time.elapsed();
                        println!("[Hub] End time: {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
                        println!("[Hub] Total elapsed: {:.1}s ({} min {:.1}s)", 
                            elapsed.as_secs_f64(),
                            elapsed.as_secs() / 60,
                            elapsed.as_secs_f64() % 60.0);
                    }
                    println!("<promise>COMPLETE</promise>");
                }
                Err(e) => {
                    eprintln!("[Hub] Final hub checks failed: {}", e);
                    return Err(e);
                }
            }
            break;
        }

        if active_workers.len() < num_workers {
            let ready_tasks = get_ready_tasks(&tasks);

            let active_scopes: Vec<Vec<String>> = active_workers
                .iter()
                .map(|a| a.task.scope.clone())
                .collect();

            for task in ready_tasks {
                if active_workers.len() >= num_workers {
                    break;
                }

                let mut overlaps = false;
                for active_scope in &active_scopes {
                    if scopes_overlap(&task.scope, active_scope) {
                        overlaps = true;
                        break;
                    }
                }

                if overlaps {
                    continue;
                }

                worker_counter += 1;
                let worker_id = format!("worker-{}", worker_counter);

                println!("[Hub] Assigning task {} to {}", task.id, worker_id);

                create_worker_clone(&worker_id)?;
                let worker_path = Path::new(".merkabah/workers").join(&worker_id);
                setup_sparse_checkout(&worker_path, &task.scope)?;

                let current_exe = std::env::current_exe()?;
                let mut cmd = Command::new(current_exe);
                cmd.arg("worker")
                    .arg("--id")
                    .arg(&worker_id)
                    .arg("--task-id")
                    .arg(&task.id)
                    .arg("--max-iters")
                    .arg(max_worker_iters.to_string());

                if !agent_cmd.is_empty() {
                    cmd.arg("--");
                    cmd.args(agent_cmd);
                }

                let process = cmd.spawn()?;

                active_workers.push(WorkerAssignment {
                    worker_id: worker_id.clone(),
                    task: task.clone(),
                    process,
                });

                if let Some(t) = tasks.iter_mut().find(|t| t.id == task.id) {
                    t.status = TaskStatus::Assigned;
                    t.assigned_to = Some(worker_id);
                }
                save_tasks(&tasks)?;
            }
        }

        let failed_ids: std::collections::HashSet<String> = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Failed)
            .map(|t| t.id.clone())
            .collect();

        for task in tasks.iter_mut() {
            if task.status == TaskStatus::Pending {
                let has_failed_deps = task.deps.iter().any(|dep| failed_ids.contains(dep));
                if has_failed_deps {
                    println!("[Hub] Task {} is blocked due to failed dependencies", task.id);
                    task.status = TaskStatus::Blocked;
                }
            }
        }
        save_tasks(&tasks)?;

        if active_workers.is_empty() {
            let has_pending = tasks.iter().any(|t| t.status == TaskStatus::Pending);
            if !has_pending {
                println!("[Hub] No more work to assign");
                if show_time {
                    let elapsed = start_time.elapsed();
                    println!("[Hub] End time: {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
                    println!("[Hub] Total elapsed: {:.1}s ({} min {:.1}s)", 
                        elapsed.as_secs_f64(),
                        elapsed.as_secs() / 60,
                        elapsed.as_secs_f64() % 60.0);
                }
                break;
            }
        }

        thread::sleep(Duration::from_millis(poll_ms));
    }

    Ok(())
}

fn run_checks(checks_file: &Path, work_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if !checks_file.exists() {
        return Ok(());
    }

    let content = fs::read_to_string(checks_file)?;
    let commands: Vec<&str> = content.lines().filter(|line| !line.trim().is_empty()).collect();

    if commands.is_empty() {
        return Ok(());
    }

    println!("[Checks] Running checks from {}", checks_file.display());

    for cmd_line in commands {
        let cmd_line = cmd_line.trim();
        println!("[Checks] Running: {}", cmd_line);

        let parts: Vec<&str> = cmd_line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }

        let output = Command::new(parts[0])
            .args(&parts[1..])
            .current_dir(work_dir)
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "Check failed: {} (exit code: {})\nstderr: {}",
                cmd_line,
                output.status.code().unwrap_or(-1),
                stderr
            ).into());
        }

        println!("[Checks] {} passed", cmd_line);
    }

    Ok(())
}

fn run_worker(
    worker_id: &str,
    task_id: &str,
    max_iters: usize,
    agent_cmd: &[String],
    task_scope: &[String],
    task_desc: &str,
    task_verify: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let worker_path = Path::new(".merkabah/workers").join(worker_id);

    if !worker_path.exists() {
        return Err(format!("Worker directory not found: {}", worker_path.display()).into());
    }

    // Read the prompt template
    let prompt_path = worker_path.join(".merkabah/templates/WORKER_PROMPT.md");
    let prompt_template = if prompt_path.exists() {
        fs::read_to_string(&prompt_path)?
    } else {
        WORKER_PROMPT_TEMPLATE.to_string()
    };

    // Build the full prompt with task details
    let verify_cmds = task_verify.iter()
        .map(|v| format!("  - `{}`", v))
        .collect::<Vec<_>>()
        .join("\n");

    let prompt = format!(
        "{}\n\n## Assigned Task\n\n**ID:** {}\n**Description:** {}\n\n**Verify commands:**\n{}\n",
        prompt_template,
        task_id,
        task_desc,
        verify_cmds
    );

    let base_sha = get_head_sha(&worker_path)?;

    let mut complete = false;
    let mut iterations = 0;

    for iter in 1..=max_iters {
        iterations = iter;
        println!("[Worker {}] Iteration {}/{}", worker_id, iter, max_iters);

        if agent_cmd.is_empty() {
            return Err("Agent command cannot be empty".into());
        }

        // Spawn the agent command and pipe the prompt to stdin
        let mut child = Command::new(&agent_cmd[0])
            .args(&agent_cmd[1..])
            .current_dir(&worker_path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;

        // Write prompt to stdin
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(prompt.as_bytes())?;
        }

        let output = child.wait_with_output()?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        println!("[Worker {}] stdout: {}", worker_id, stdout);
        if !stderr.is_empty() {
            eprintln!("[Worker {}] stderr: {}", worker_id, stderr);
        }

        if stdout.contains("<promise>COMPLETE</promise>") {
            println!("[Worker {}] Found COMPLETE token", worker_id);
            complete = true;
        }

        if !is_tree_clean(&worker_path)? {
            return Err(format!(
                "Worker {} tree is dirty after iteration {}. All changes must be committed.",
                worker_id, iter
            ).into());
        }

        if complete {
            break;
        }
    }

    let head_sha = get_head_sha(&worker_path)?;
    let changed_files = get_changed_files(&worker_path, &base_sha)?;
    let needs_split = check_needs_split(&changed_files, task_scope);

    let checks_worker = worker_path.join("..").join("..").join("CHECKS_WORKER.txt");
    if let Err(e) = run_checks(&checks_worker, &worker_path) {
        return Err(format!("Worker checks failed: {}", e).into());
    }

    let result = WorkerResult {
        task_id: task_id.to_string(),
        status: if complete { "complete" } else { "incomplete" }.to_string(),
        iterations,
        message: if complete {
            format!("Task completed in {} iterations", iterations)
        } else {
            format!("Reached max iterations ({}) without completion", max_iters)
        },
        head_sha,
        changed_files,
        needs_split,
    };

    let result_path = worker_path.join("result.json");
    let result_json = serde_json::to_string_pretty(&result)?;
    fs::write(result_path, result_json)?;

    if complete {
        Ok(())
    } else {
        Err(format!("Task did not complete within {} iterations", max_iters).into())
    }
}

fn main() {
    let cli = Cli::parse();

    match cli.command {
        Commands::Init => {
            init_merkabah().expect("Failed to initialize .merkabah/");
            println!("Initialized .merkabah/ directory structure");
        }
        Commands::Swarm { workers, max_worker_iters, max_retries, poll_ms, time, agent_cmd } => {
            if let Err(e) = run_swarm(workers, max_worker_iters, max_retries, poll_ms, &agent_cmd, time) {
                eprintln!("Swarm failed: {}", e);
                std::process::exit(1);
            }
        }
        Commands::Worker { id, task_id, max_iters, agent_cmd } => {
            let tasks = load_tasks().expect("Failed to load tasks");
            let task = tasks.iter().find(|t| t.id == task_id);
            let scope = task.map(|t| t.scope.clone()).unwrap_or_default();
            let desc = task.map(|t| t.desc.as_str()).unwrap_or("");
            let verify = task.map(|t| t.verify.clone()).unwrap_or_default();

            if let Err(e) = run_worker(&id, &task_id, max_iters, &agent_cmd, &scope, desc, &verify) {
                eprintln!("Worker {} failed: {}", id, e);
                std::process::exit(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scopes_overlap_identical() {
        let scope1 = vec!["src/".to_string()];
        let scope2 = vec!["src/".to_string()];
        assert!(scopes_overlap(&scope1, &scope2));
    }

    #[test]
    fn test_scopes_overlap_parent_child() {
        let scope1 = vec!["src/".to_string()];
        let scope2 = vec!["src/lib/".to_string()];
        assert!(scopes_overlap(&scope1, &scope2));
    }

    #[test]
    fn test_scopes_no_overlap_different_dirs() {
        let scope1 = vec!["src/".to_string()];
        let scope2 = vec!["tests/".to_string()];
        assert!(!scopes_overlap(&scope1, &scope2));
    }

    #[test]
    fn test_scopes_overlap_empty_scope() {
        let scope1 = vec![];
        let scope2 = vec!["src/".to_string()];
        assert!(scopes_overlap(&scope1, &scope2));
    }

    #[test]
    fn test_scopes_overlap_multiple_paths() {
        let scope1 = vec!["src/".to_string(), "lib/".to_string()];
        let scope2 = vec!["tests/".to_string(), "lib/utils/".to_string()];
        assert!(scopes_overlap(&scope1, &scope2));
    }

    #[test]
    fn test_scopes_no_overlap_multiple_paths() {
        let scope1 = vec!["src/".to_string(), "lib/".to_string()];
        let scope2 = vec!["tests/".to_string(), "docs/".to_string()];
        assert!(!scopes_overlap(&scope1, &scope2));
    }
}
