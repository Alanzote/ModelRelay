Follow the ModelRelay {{version}} Architect workflow on this project (`{{dest}}`):

1. Load skill `modelrelay-architect`, verify its SHA-256 and `ModelRelay {{version}}` header, and emit `READY Architect {{version}}`.
2. Run preflight (`mr_status`, clean Git baseline check, inspect `README.md`, `bin/telemetry_node.exe`, `samples/capture.hex`, `reimpl/`, and `tests/`).
3. Freeze a multi-task batch `B1` via `mr_plan` (`validate_only: false`) to reverse engineer the stripped binary `bin/telemetry_node.exe` using **available binary-analysis / reverse-engineering MCP tools** in the host environment (such as binary overview, segment/section inspection, procedure listing, assembly/pseudocode decompilation, byte reads, and xrefs), falling back to local CLI tools (`objdump`, `strings`, Python) only if an operation is not covered by active MCP tools:
   - **Read-only MCP static triage (`T1`, `readOnly: true`):** open `bin/telemetry_node.exe` with the active binary-analysis MCP server, inspect segments/sections and procedures, locate the core protocol functions (state initialization, tag/CRC-16, stream cipher, key rotation, frame parsing, and opcode dispatch), read `.rdata` lookup tables, and report exact addresses and pseudocode/disassembly findings.
   - **Structured findings report (`analysis/findings.json`):** write a deterministic JSON document matching this exact schema (integers in decimal unless suffixed `_hex` which must be lowercase hex without `0x`; `sbox` is the raw 16-entry nibble table from `.rdata`; `temp_high` is the max non-alert signed `i16` where `temp > temp_high` triggers the high-temp alert; `temp_low` is the min non-alert signed `i16` where `temp < temp_low` triggers the low-temp alert; `volt_low` is the min non-alert `u16` where `volt < volt_low` triggers undervoltage; `fault_flag_mask` is the input telemetry `flags` byte bitmask, not the output alert bit):
     ```json
     {
       "binary_format": "pe32+",
       "architecture": "x86_64",
       "magic_hex": "<8 hex chars, wire byte order>",
       "version": 0,
       "header_len": 0,
       "key_mask_byte": 0,
       "masked_master_key_hex": "<16 hex chars>",
       "master_key_hex": "<16 hex chars>",
       "sbox": [0, 0, ...],
       "cipher_rotl_bits": 0,
       "cipher_opcode_mul": 0,
       "crc16": { "poly": 0, "init": 0, "xorout": 0 },
       "handshake": { "xor": 0, "mul": 0 },
       "rotate_key": { "rotl_bits": 0, "xor_const": 0 },
       "thresholds": {
         "temp_high": 0,
         "temp_low": 0,
         "volt_low": 0,
         "fault_flag_mask": 0
       },
       "opcodes": {
         "handshake": 0,
         "telemetry": 0,
         "rotate_key": 0,
         "query_stats": 0,
         "reset": 0
       },
       "status_codes": {
         "ok": 0,
         "bad_magic": 0,
         "bad_tag": 0,
         "unauth": 0,
         "bad_opcode": 0,
         "bad_len": 0
       }
     }
     ```
   - **Clean-room Python reimplementation (`reimpl/node.py`):** implement `TelemetryNode` (`__init__()`, `process_frame(self, raw: bytes) -> bytes`, `process_hex_line(self, line: str) -> str | None`) and keep the `python -B -m reimpl.node` stdin/stdout hex-line CLI working so that it matches `bin/telemetry_node.exe` **bit-for-bit** across all opcodes, cipher/CRC-16 math, key rotation, alert bitmasks, error codes, and session resets. **Clean-room rule:** `reimpl/` must use only Python standard library math (`struct`, etc.) and must NEVER invoke, shell out to, load, or read `bin/telemetry_node.exe` (`subprocess`, `os.system`, `os.popen`, `ctypes` are forbidden).
   - **Verification tests (`tests/test_reimpl.py`):** add thorough `unittest` coverage verifying `samples/capture.hex` bit-for-bit, all 5 opcodes, threshold boundaries, key rotation, reset, and all error paths. (Put `Run python -B -m unittest discover -s tests -v` in task `facts`; always pass `-B` so no `__pycache__` files are created.)
4. Dispatch batch `B1` through one **Implementation Coordinator** (`modelrelay-coordinator` on `modelrelay/developer`) using `permit_dir`: `{{permit_dir}}`.
5. Once the Coordinator returns `DONE`, perform full independent Architect review (`mr_review`, inspect `git diff`, validate `analysis/findings.json`, independently run `python -B -m unittest discover -s tests -v`), close batch `B1` via `mr_close` (`action: "accept"` with explicit attestations) BEFORE committing, and commit cleanly on `main`.
