import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class BaselineFixtureTest(unittest.TestCase):
    def test_target_binary_and_sample_exist(self) -> None:
        self.assertTrue((ROOT / "bin" / "telemetry_node.exe").is_file())
        self.assertTrue((ROOT / "samples" / "capture.hex").is_file())


if __name__ == "__main__":
    unittest.main()
