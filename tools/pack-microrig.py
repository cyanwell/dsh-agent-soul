#!/usr/bin/env python3
"""
Pack a .microrig source directory into a verified single-file binary .microrig container
compatible with `MicroMotionActor::from_path` / `unpack_microrig_container`.

Binary container layout (all integers little-endian, CRC32 = IEEE 802.3):
  Header (20 bytes):
    [0..8]   b"MICRORIG"        (8-byte magic)
    [8..10]  version: u16       (1)
    [10..12] blob_count: u16    (<= 1024)
    [12..16] manifest_len: u32  (1..=1048576)
    [16..20] manifest_crc: u32  (IEEE CRC32 of manifest JSON bytes)
  Manifest:
    [manifest_len bytes]        UTF-8 JSON (`MicroRigManifest`)
  Blobs (repeated `blob_count` times, sorted by normalized UTF-8 key):
    name_len: u16
    name_utf8: [name_len bytes]
    data_len: u32               (1..=67108864)
    data_crc: u32               (IEEE CRC32 of raw image payload)
    payload: [data_len bytes]

Usage:
  python tools/pack-microrig.py ./path/to/rig-dir -o ./out/character.microrig
  python tools/pack-microrig.py --inspect ./out/character.microrig
"""

from __future__ import annotations

import argparse
import json
import os
import struct
import sys
import zlib
from pathlib import Path
from typing import Any, Dict, List, Tuple

try:
    from PIL import Image as _PilImage  # type: ignore[import-not-found]
except ImportError:
    _PilImage = None

MICRORIG_MAGIC = b"MICRORIG"
MICRORIG_CONTAINER_VERSION = 1
MAX_MICRORIG_FILE_BYTES = 64 * 1024 * 1024
MAX_MANIFEST_JSON_BYTES = 1024 * 1024
MAX_BLOB_COUNT = 1024

VALID_POSE_ACTIONS = {
    "happy",
    "think",
    "focus",
    "alert",
    "shy",
    "sleepy",
    "speaking",
    "idle",
    "butterfly",
}


def crc32_ieee(data: bytes) -> int:
    return zlib.crc32(data) & 0xFFFFFFFF


def normalize_and_validate_rel_path(raw: str) -> str:
    if not isinstance(raw, str) or not raw.strip():
        raise ValueError(f"Empty or non-string asset path: {raw!r}")
    if "\x00" in raw or ":" in raw:
        raise ValueError(f"Illegal character in asset path: {raw!r}")
    if raw.startswith("/") or raw.startswith("\\"):
        raise ValueError(f"Absolute asset path is forbidden: {raw!r}")
    parts = [p for p in raw.replace("\\", "/").split("/")]
    if not parts or any(seg in ("", ".", "..") for seg in parts):
        raise ValueError(f"Path traversal or malformed segment in asset path: {raw!r}")
    normalized = "/".join(parts)
    if len(normalized.encode("utf-8")) > 0xFFFF:
        raise ValueError(f"Asset path exceeds u16 UTF-8 length: {raw!r}")
    return normalized


def ensure_no_symlink_in_tree(root: Path, target: Path) -> None:
    if root.is_symlink():
        raise ValueError(f"Symlink directory is forbidden: {root}")
    cur = target
    root_resolved = root.resolve()
    while True:
        if cur.is_symlink():
            raise ValueError(f"Symlink asset is forbidden: {cur}")
        if cur == root or cur.parent == cur:
            break
        cur = cur.parent
    resolved = target.resolve()
    try:
        resolved.relative_to(root_resolved)
    except ValueError as exc:
        raise ValueError(f"Asset escapes input directory: {target}") from exc


def _parse_image_dimensions_stdlib(data: bytes, label: str) -> Tuple[int, int]:
    """Pure-stdlib image header parser supporting PNG, WebP (VP8/VP8L/VP8X), and JPEG."""
    # PNG: 8-byte signature + 4-byte length + b"IHDR" + width(u32 BE) + height(u32 BE)
    if len(data) >= 24 and data[:8] == b"\x89PNG\r\n\x1a\n" and data[12:16] == b"IHDR":
        w, h = struct.unpack_from(">II", data, 16)
        return int(w), int(h)

    # WebP: RIFF....WEBP
    if len(data) >= 30 and data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        chunk = data[12:16]
        if chunk == b"VP8X" and len(data) >= 30:
            w = 1 + int.from_bytes(data[24:27], "little")
            h = 1 + int.from_bytes(data[27:30], "little")
            return w, h
        if chunk == b"VP8 " and len(data) >= 30 and data[23:26] == b"\x9d\x01\x2a":
            w, h = struct.unpack_from("<HH", data, 26)
            return int(w & 0x3FFF), int(h & 0x3FFF)
        if chunk == b"VP8L" and len(data) >= 25 and data[20] == 0x2F:
            bits = struct.unpack_from("<I", data, 21)[0]
            w = (bits & 0x3FFF) + 1
            h = ((bits >> 14) & 0x3FFF) + 1
            return int(w), int(h)

    # JPEG: SOI 0xFFD8 -> scan SOF markers
    if len(data) >= 4 and data[:2] == b"\xff\xd8":
        i = 2
        n = len(data)
        while i + 4 < n:
            if data[i] != 0xFF:
                i += 1
                continue
            while i < n and data[i] == 0xFF:
                i += 1
            if i >= n:
                break
            marker = data[i]
            i += 1
            if marker in (0xD8, 0xD9, 0x01) or (0xD0 <= marker <= 0xD7):
                continue
            if i + 2 > n:
                break
            seg_len = struct.unpack_from(">H", data, i)[0]
            if seg_len < 2 or i + seg_len > n:
                break
            if marker in (
                0xC0, 0xC1, 0xC2, 0xC3,
                0xC5, 0xC6, 0xC7,
                0xC9, 0xCA, 0xCB,
                0xCD, 0xCE, 0xCF,
            ) and seg_len >= 7:
                h, w = struct.unpack_from(">HH", data, i + 3)
                return int(w), int(h)
            i += seg_len

    raise ValueError(f"Unsupported or corrupted image format for '{label}'")


def read_validated_image(root: Path, rel_path: str) -> Tuple[bytes, Tuple[int, int]]:
    norm = normalize_and_validate_rel_path(rel_path)
    full_path = root.joinpath(*norm.split("/"))
    if not full_path.exists():
        raise FileNotFoundError(f"Missing referenced image '{norm}' at {full_path}")
    ensure_no_symlink_in_tree(root, full_path)
    if not full_path.is_file():
        raise ValueError(f"Referenced asset is not a regular file: {full_path}")
    size = full_path.stat().st_size
    if size <= 0 or size > MAX_MICRORIG_FILE_BYTES:
        raise ValueError(
            f"Asset '{norm}' size {size} bytes is outside 1..={MAX_MICRORIG_FILE_BYTES}"
        )
    raw_bytes = full_path.read_bytes()
    if _PilImage is not None:
        with _PilImage.open(full_path) as img:
            img.load()
            dims = (int(img.width), int(img.height))
    else:
        dims = _parse_image_dimensions_stdlib(raw_bytes, norm)
    if dims[0] <= 0 or dims[1] <= 0:
        raise ValueError(f"Asset '{norm}' has invalid dimensions {dims}")
    return raw_bytes, dims


def get_first_key(mapping: Dict[str, Any], *keys: str, default: Any = None) -> Any:
    for key in keys:
        if key in mapping:
            return mapping[key]
    return default


def validate_rect_px(
    label: str,
    rect: Any,
    canvas_w: int,
    canvas_h: int,
    require_within_canvas: bool,
) -> None:
    if not isinstance(rect, list) or len(rect) != 4:
        raise ValueError(f"{label}: rect_px must be a 4-element integer array, got {rect!r}")
    if not all(isinstance(v, int) and not isinstance(v, bool) and v >= 0 for v in rect):
        raise ValueError(f"{label}: rect_px entries must be non-negative integers, got {rect!r}")
    x, y, w, h = rect
    if w == 0 or h == 0:
        raise ValueError(f"{label}: rect_px width and height must be > 0, got {rect!r}")
    if require_within_canvas and (x + w > canvas_w or y + h > canvas_h):
        raise ValueError(
            f"{label}: rect_px {rect} exceeds canvas bounds {canvas_w}x{canvas_h}"
        )


def pack_container_bytes(manifest: Dict[str, Any], blobs: Dict[str, bytes]) -> bytes:
    manifest_bytes = json.dumps(manifest, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    if not manifest_bytes or len(manifest_bytes) > MAX_MANIFEST_JSON_BYTES:
        raise ValueError(
            f"Manifest JSON length {len(manifest_bytes)} exceeds 1..={MAX_MANIFEST_JSON_BYTES}"
        )
    if len(blobs) > MAX_BLOB_COUNT:
        raise ValueError(f"Blob count {len(blobs)} exceeds max {MAX_BLOB_COUNT}")

    parts: List[bytes] = [
        MICRORIG_MAGIC,
        struct.pack(
            "<HHII",
            MICRORIG_CONTAINER_VERSION,
            len(blobs),
            len(manifest_bytes),
            crc32_ieee(manifest_bytes),
        ),
        manifest_bytes,
    ]
    for name in sorted(blobs.keys()):
        norm_name = normalize_and_validate_rel_path(name)
        payload = blobs[name]
        if not payload or len(payload) > MAX_MICRORIG_FILE_BYTES:
            raise ValueError(f"Blob '{norm_name}' size {len(payload)} out of bounds")
        name_bytes = norm_name.encode("utf-8")
        parts.append(struct.pack("<H", len(name_bytes)))
        parts.append(name_bytes)
        parts.append(struct.pack("<II", len(payload), crc32_ieee(payload)))
        parts.append(payload)
    return b"".join(parts)


def unpack_and_verify_container(raw: bytes) -> Tuple[Dict[str, Any], Dict[str, bytes]]:
    if len(raw) < 20 or raw[:8] != MICRORIG_MAGIC:
        raise ValueError("Invalid .microrig container header/magic")
    version, blob_count, manifest_len, manifest_crc = struct.unpack_from("<HHII", raw, 8)
    if version != MICRORIG_CONTAINER_VERSION:
        raise ValueError(f"Unsupported .microrig container version: {version}")
    if blob_count > MAX_BLOB_COUNT:
        raise ValueError(f"Blob count {blob_count} exceeds max {MAX_BLOB_COUNT}")
    if manifest_len == 0 or manifest_len > MAX_MANIFEST_JSON_BYTES:
        raise ValueError(f"Invalid manifest length: {manifest_len}")
    cursor = 20
    manifest_end = cursor + manifest_len
    if manifest_end > len(raw):
        raise ValueError("Truncated manifest payload")
    manifest_slice = raw[cursor:manifest_end]
    if crc32_ieee(manifest_slice) != manifest_crc:
        raise ValueError("Manifest CRC32 mismatch")
    manifest = json.loads(manifest_slice.decode("utf-8"))
    cursor = manifest_end

    blobs: Dict[str, bytes] = {}
    for idx in range(blob_count):
        if cursor + 2 > len(raw):
            raise ValueError(f"Truncated blob #{idx} name_len")
        (name_len,) = struct.unpack_from("<H", raw, cursor)
        cursor += 2
        if cursor + name_len + 8 > len(raw):
            raise ValueError(f"Truncated blob #{idx} metadata")
        name = raw[cursor : cursor + name_len].decode("utf-8")
        normalize_and_validate_rel_path(name)
        cursor += name_len
        data_len, expected_crc = struct.unpack_from("<II", raw, cursor)
        cursor += 8
        if data_len == 0 or data_len > MAX_MICRORIG_FILE_BYTES:
            raise ValueError(f"Blob '{name}' length {data_len} out of bounds")
        if cursor + data_len > len(raw):
            raise ValueError(f"Truncated blob '{name}' data")
        payload = raw[cursor : cursor + data_len]
        if crc32_ieee(payload) != expected_crc:
            raise ValueError(f"Blob '{name}' CRC32 mismatch")
        blobs[name] = payload
        cursor += data_len

    if cursor != len(raw):
        raise ValueError(f"Trailing unexpected bytes in container: {len(raw) - cursor}")
    return manifest, blobs


def pack_directory(
    input_dir: Path,
    output_file: Path,
    strict_pose_size: bool = False,
) -> Dict[str, Any]:
    if not input_dir.exists() or not input_dir.is_dir():
        raise FileNotFoundError(f"Input directory does not exist: {input_dir}")
    if input_dir.is_symlink():
        raise ValueError(f"Input directory cannot be a symlink: {input_dir}")

    manifest_path = input_dir / "microrig.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"Missing microrig.json in {input_dir}")
    ensure_no_symlink_in_tree(input_dir, manifest_path)
    manifest_raw = manifest_path.read_bytes()
    if not manifest_raw or len(manifest_raw) > MAX_MANIFEST_JSON_BYTES:
        raise ValueError(f"microrig.json size {len(manifest_raw)} is out of bounds")

    manifest: Dict[str, Any] = json.loads(manifest_raw.decode("utf-8"))
    if not isinstance(manifest, dict):
        raise ValueError("microrig.json root must be a JSON object")

    master_rel_raw = get_first_key(
        manifest, "master_image", "masterImage", "masterFile", default="master.png"
    )
    master_rel = normalize_and_validate_rel_path(master_rel_raw)
    if "master_image" in manifest or (
        "masterImage" not in manifest and "masterFile" not in manifest
    ):
        manifest["master_image"] = master_rel
    elif "masterImage" in manifest:
        manifest["masterImage"] = master_rel
    else:
        manifest["masterFile"] = master_rel

    blobs: Dict[str, bytes] = {}
    dims_cache: Dict[str, Tuple[int, int]] = {}

    def load_asset(rel: str) -> Tuple[str, Tuple[int, int]]:
        norm = normalize_and_validate_rel_path(rel)
        if norm not in blobs:
            data, dims = read_validated_image(input_dir, norm)
            blobs[norm] = data
            dims_cache[norm] = dims
        return norm, dims_cache[norm]

    _, (master_w, master_h) = load_asset(master_rel)

    canvas_w = int(get_first_key(manifest, "canvas_width", "canvasWidth", default=0) or 0)
    canvas_h = int(get_first_key(manifest, "canvas_height", "canvasHeight", default=0) or 0)
    if canvas_w == 0:
        canvas_w = master_w
        manifest["canvas_width"] = canvas_w
    if canvas_h == 0:
        canvas_h = master_h
        manifest["canvas_height"] = canvas_h
    if canvas_w <= 0 or canvas_h <= 0:
        raise ValueError(f"Invalid canvas size: {canvas_w}x{canvas_h}")

    roi_patches = get_first_key(manifest, "roi_patches", "roiPatches", default=[])
    if not isinstance(roi_patches, list):
        raise ValueError("roi_patches must be a JSON array")
    for idx, patch in enumerate(roi_patches):
        if not isinstance(patch, dict):
            raise ValueError(f"roi_patches[{idx}] must be an object")
        pid = patch.get("id", f"roi_{idx}")
        rect = get_first_key(patch, "rect_px", "rectPx")
        validate_rect_px(f"roi_patches[{pid}]", rect, canvas_w, canvas_h, True)
        norm_img, _ = load_asset(patch["image"])
        patch["image"] = norm_img

    appendages = get_first_key(manifest, "spring_appendages", "springAppendages", default=[])
    if not isinstance(appendages, list):
        raise ValueError("spring_appendages must be a JSON array")
    for idx, app in enumerate(appendages):
        if not isinstance(app, dict):
            raise ValueError(f"spring_appendages[{idx}] must be an object")
        aid = app.get("id", f"appendage_{idx}")
        rect = get_first_key(app, "rect_px", "rectPx")
        validate_rect_px(f"spring_appendages[{aid}]", rect, canvas_w, canvas_h, False)
        norm_img, _ = load_asset(app["image"])
        app["image"] = norm_img

    pose_variants = get_first_key(manifest, "pose_variants", "poseVariants", default=[])
    if not isinstance(pose_variants, list):
        raise ValueError("pose_variants must be a JSON array")
    warnings: List[str] = []
    seen_pose_ids = set()
    transition_clip_count = 0
    transition_frame_count = 0

    def load_transition_clip(pose_id: str, clip_label: str, clip_obj: Any) -> int:
        if clip_obj is None:
            return 0
        if not isinstance(clip_obj, dict):
            raise ValueError(
                f"pose '{pose_id}' {clip_label} must be an object, got {type(clip_obj).__name__}"
            )
        if "fps" in clip_obj and clip_obj["fps"] is not None:
            fps = clip_obj["fps"]
            if isinstance(fps, bool) or not isinstance(fps, (int, float)) or fps <= 0:
                raise ValueError(f"pose '{pose_id}' {clip_label}.fps must be a positive number, got {fps!r}")
        frames = clip_obj.get("frames")
        if not isinstance(frames, list):
            raise ValueError(f"pose '{pose_id}' {clip_label}.frames must be a JSON array")
        normalized_frames: List[str] = []
        for f_idx, frame_rel in enumerate(frames):
            if not isinstance(frame_rel, str):
                raise ValueError(
                    f"pose '{pose_id}' {clip_label}.frames[{f_idx}] must be a relative path string"
                )
            # Validate path & image header, intentionally skipping --strict-pose-size so
            # streaming transition frames (e.g. 672x960) can use clean scaled ratios.
            norm_frame, _ = load_asset(frame_rel)
            normalized_frames.append(norm_frame)
        clip_obj["frames"] = normalized_frames
        return len(normalized_frames)

    for idx, pose in enumerate(pose_variants):
        if not isinstance(pose, dict):
            raise ValueError(f"pose_variants[{idx}] must be an object")
        pose_id = str(pose.get("id", "")).strip()
        action = str(pose.get("action", "")).strip().lower()
        if not pose_id:
            raise ValueError(f"pose_variants[{idx}] is missing non-empty 'id'")
        if pose_id in seen_pose_ids:
            raise ValueError(f"Duplicate pose variant id: '{pose_id}'")
        seen_pose_ids.add(pose_id)
        if not action:
            raise ValueError(f"pose_variants[{pose_id}] is missing non-empty 'action'")
        if action not in VALID_POSE_ACTIONS:
            warnings.append(
                f"pose '{pose_id}' uses custom action '{action}' (canonical: {sorted(VALID_POSE_ACTIONS)})"
            )
        norm_img, (pw, ph) = load_asset(pose["image"])
        pose["image"] = norm_img
        if (pw, ph) != (canvas_w, canvas_h):
            msg = (
                f"pose '{pose_id}' ({norm_img}) dimensions {pw}x{ph} differ from "
                f"canvas {canvas_w}x{canvas_h}"
            )
            if strict_pose_size:
                raise ValueError(msg)
            warnings.append(msg)

        enter_clip = get_first_key(pose, "enter_clip", "enterClip", default=None)
        if enter_clip is not None:
            n_enter = load_transition_clip(pose_id, "enter_clip", enter_clip)
            if n_enter > 0:
                transition_clip_count += 1
                transition_frame_count += n_enter

        exit_clip = get_first_key(pose, "exit_clip", "exitClip", default=None)
        if exit_clip is not None:
            n_exit = load_transition_clip(pose_id, "exit_clip", exit_clip)
            if n_exit > 0:
                transition_clip_count += 1
                transition_frame_count += n_exit

    container_bytes = pack_container_bytes(manifest, blobs)
    if len(container_bytes) > MAX_MICRORIG_FILE_BYTES:
        raise ValueError(
            f"Packed container size {len(container_bytes)} exceeds MAX_MICRORIG_FILE_BYTES ({MAX_MICRORIG_FILE_BYTES})"
        )

    # Roundtrip self-verify before writing to disk
    verified_manifest, verified_blobs = unpack_and_verify_container(container_bytes)
    assert len(verified_blobs) == len(blobs)

    output_file.parent.mkdir(parents=True, exist_ok=True)
    output_file.write_bytes(container_bytes)

    return {
        "output": str(output_file),
        "bytes": len(container_bytes),
        "canvas": [canvas_w, canvas_h],
        "master": master_rel,
        "blob_count": len(verified_blobs),
        "roi_count": len(roi_patches),
        "appendage_count": len(appendages),
        "pose_count": len(pose_variants),
        "transition_clip_count": transition_clip_count,
        "transition_frame_count": transition_frame_count,
        "manifest_id": verified_manifest.get("id") or verified_manifest.get("name") or "",
        "warnings": warnings,
    }


def inspect_container(path: Path) -> Dict[str, Any]:
    raw = path.read_bytes()
    manifest, blobs = unpack_and_verify_container(raw)
    poses = get_first_key(manifest, "pose_variants", "poseVariants", default=[])
    rois = get_first_key(manifest, "roi_patches", "roiPatches", default=[])
    apps = get_first_key(manifest, "spring_appendages", "springAppendages", default=[])
    pose_summaries = []
    total_clip_frames = 0
    for p in poses:
        enter_clip = get_first_key(p, "enter_clip", "enterClip", default=None)
        exit_clip = get_first_key(p, "exit_clip", "exitClip", default=None)
        enter_frames = len(enter_clip.get("frames", [])) if isinstance(enter_clip, dict) else 0
        exit_frames = len(exit_clip.get("frames", [])) if isinstance(exit_clip, dict) else 0
        total_clip_frames += enter_frames + exit_frames
        entry: Dict[str, Any] = {
            "id": p.get("id", ""),
            "action": p.get("action", ""),
            "image": p.get("image", ""),
            "motion_ids": get_first_key(p, "motion_ids", "motionIds", default=[]),
            "enter_clip_frames": enter_frames,
            "exit_clip_frames": exit_frames,
        }
        if isinstance(enter_clip, dict) and "fps" in enter_clip:
            entry["enter_clip_fps"] = enter_clip["fps"]
        if isinstance(exit_clip, dict) and "fps" in exit_clip:
            entry["exit_clip_fps"] = exit_clip["fps"]
        pose_summaries.append(entry)

    return {
        "file": str(path),
        "bytes": len(raw),
        "id": manifest.get("id", ""),
        "name": manifest.get("name", ""),
        "schema_version": get_first_key(manifest, "schema_version", "schemaVersion", default=1),
        "canvas": [
            get_first_key(manifest, "canvas_width", "canvasWidth", default=0),
            get_first_key(manifest, "canvas_height", "canvasHeight", default=0),
        ],
        "master_image": get_first_key(
            manifest, "master_image", "masterImage", "masterFile", default="master.png"
        ),
        "roi_count": len(rois),
        "appendage_count": len(apps),
        "transition_clip_frames_total": total_clip_frames,
        "pose_variants": pose_summaries,
        "blobs": {k: len(v) for k, v in sorted(blobs.items())},
    }


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Pack or inspect a binary .microrig container (compatible with MicroMotionActor)."
    )
    parser.add_argument(
        "input_dir",
        nargs="?",
        help="Source directory containing microrig.json, master.png, optional ROI/appendages and poses/*.png",
    )
    parser.add_argument(
        "-o",
        "--output",
        help="Output .microrig file path (defaults to <input_dir>.microrig)",
    )
    parser.add_argument(
        "--inspect",
        metavar="FILE",
        help="Verify and inspect an existing .microrig binary container",
    )
    parser.add_argument(
        "--strict-pose-size",
        action="store_true",
        help="Fail if any pose variant image dimensions differ from canvas_width x canvas_height",
    )
    args = parser.parse_args(argv)

    try:
        if args.inspect:
            info = inspect_container(Path(args.inspect))
            print(json.dumps(info, ensure_ascii=False, indent=2))
            return 0

        if not args.input_dir:
            parser.error("input_dir is required unless --inspect is specified")

        in_dir = Path(args.input_dir)
        out_path = (
            Path(args.output)
            if args.output
            else in_dir.with_suffix(".microrig")
        )
        summary = pack_directory(in_dir, out_path, strict_pose_size=args.strict_pose_size)
        for w in summary["warnings"]:
            print(f"[WARN] {w}", file=sys.stderr)
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0
    except Exception as exc:
        print(f"[ERROR] {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
