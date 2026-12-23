"""Independent acceptance for the disposable role trial."""
from pathlib import Path
import runpy
import sys


def main():
    label = runpy.run_path(str(Path(__file__).with_name("status.py")))["label"]
    failures = []
    for active in (-1, 0, 1, 2):
        for queued in (-1, 0, 1, 2):
            for blocked in (False, True):
                if min(active, queued) < 0:
                    expected = "Invalid"
                elif blocked:
                    expected = "Blocked"
                else:
                    expected = {(False, False): "Idle", (False, True): "Waiting",
                                (True, False): "Busy", (True, True): "Busy"}[active > 0, queued > 0]
                if label(active, queued, blocked) != expected:
                    failures.append((active, queued, blocked, expected))
    print(f"{32 - len(failures)}/32 passed")
    if failures:
        print("First failure (active, queued, blocked, expected)", failures[0])
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
