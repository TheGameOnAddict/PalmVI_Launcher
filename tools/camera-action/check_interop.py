"""Compile PalmVI's producer in isolation and read its mapping with the C++ fixture."""
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
reader = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else root / "target/camera-action/check_camera.exe"
source = (root / "data/palmvi_title_input.rs").read_text(encoding="utf-8")
start = source.index("    mod camera_action {")
end = source.index("\n    }\n", start) + len("\n    }")
main = r"""
fn probe_active() -> bool { true }
fn main() {
    assert!(camera_action::publish(-312, 58, true, 1.5));
    camera_action::reset();
    assert!(camera_action::publish(-12, -13, true, 1.5));
    let status = std::process::Command::new(std::env::args_os().nth(1).unwrap())
        .arg("--read-writer").arg(std::process::id().to_string()).status().unwrap();
    assert!(status.success());
}
"""
with tempfile.TemporaryDirectory(dir=root / "target") as temp:
    harness = Path(temp) / "writer.rs"
    exe = harness.with_suffix(".exe")
    harness.write_text(source[start:end] + "\n" + main, encoding="utf-8")
    subprocess.run(["rustc", "--edition=2024", harness, "-o", exe], check=True)
    subprocess.run([exe, reader], check=True,
                   env={**os.environ, "PALMVI_CAMERA_ACTION_V1": secrets.token_hex(16)})
