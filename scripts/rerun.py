"""Rerun a package build when GitHub never found a runner for one of its jobs."""
import json
import subprocess
import sys

NOT_ACQUIRED = "was not acquired by Runner"
MOST_ATTEMPTS = 3


def should_rerun(attempt, jobs, notes):
    """True when every job that failed was never picked up by a runner.

    A person who cancels early leaves the same empty job, so `notes(job)` must
    also carry GitHub's own message. A real failure is never retried.
    """
    if attempt >= MOST_ATTEMPTS:
        return False
    lost = [job for job in jobs if job["conclusion"] not in ("success", "skipped", "neutral")]
    return bool(lost) and all(
        job["conclusion"] in ("cancelled", "failure") and not job.get("runner_id")
        and any(NOT_ACQUIRED in note for note in notes(job))
        for job in lost)


def api(path):
    out = subprocess.run(["gh", "api", path], check=True, capture_output=True, text=True, encoding="utf-8")
    return json.loads(out.stdout)


def main(repo, run):
    root = f"repos/{repo}"
    attempt = api(f"{root}/actions/runs/{run}")["run_attempt"]
    jobs = api(f"{root}/actions/runs/{run}/jobs?per_page=100")["jobs"]
    if should_rerun(attempt, jobs, lambda job: [
            note["message"] for note in api(f"{root}/check-runs/{job['id']}/annotations")]):
        subprocess.run(["gh", "run", "rerun", run, "--failed", "--repo", repo], check=True)
        print("No runner picked up a job. Started it again.")
    else:
        print("Nothing to rerun.")


if __name__ == "__main__":
    main(*sys.argv[1:])
