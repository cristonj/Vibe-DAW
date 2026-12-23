from unittest import TestCase, main

from rerun import should_rerun

LOST = "The job was not acquired by Runner of type hosted even after multiple attempts"


def job(name, conclusion, runner=1000004508):
    return {"id": name, "name": name, "conclusion": conclusion, "runner_id": runner}


class Rerun(TestCase):
    # Shaped like runs 51233010107 and 51211624544.
    lost = [job("windows", "success"), job("mac-arm64", "cancelled", 0), job("publish", "skipped", None)]

    def decide(self, jobs, notes=(LOST,), attempt=1):
        return should_rerun(attempt, jobs, lambda _: notes)

    def test_a_job_without_a_runner_is_tried_again_twice(self):
        self.assertTrue(self.decide(self.lost))
        self.assertTrue(self.decide(self.lost, attempt=2))
        self.assertFalse(self.decide(self.lost, attempt=3))

    def test_a_real_failure_is_never_tried_again(self):
        failed = [job("linux-arm64", "failure"), job("publish", "skipped", None)]
        self.assertFalse(self.decide(failed))
        self.assertFalse(self.decide(failed + self.lost))

    def test_a_canceled_run_stays_canceled(self):
        self.assertFalse(self.decide(self.lost, notes=()))
        self.assertFalse(self.decide([job("mac-x64", "cancelled")] + self.lost))

    def test_a_passing_run_is_left_alone(self):
        self.assertFalse(self.decide([job("windows", "success")]))


if __name__ == "__main__":
    main()
