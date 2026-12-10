use super::api::ir::ApiIr;

pub(crate) struct RuntimeFile {
    pub(crate) name: &'static str,
    pub(crate) contents: String,
}

pub(crate) fn render_runtime_files(api_ir: &ApiIr) -> Vec<RuntimeFile> {
    let mut files = vec![
        RuntimeFile {
            name: "errors",
            contents: runtime_errors(),
        },
        RuntimeFile {
            name: "ffi-types",
            contents: runtime_ffi_types(),
        },
        RuntimeFile {
            name: "ffi-converters",
            contents: runtime_ffi_converters(),
        },
        RuntimeFile {
            name: "rust-call",
            contents: runtime_rust_call(),
        },
    ];
    if api_ir.has_objects() {
        files.push(RuntimeFile {
            name: "objects",
            contents: runtime_objects(),
        });
    }
    if api_ir.has_callbacks() {
        files.push(RuntimeFile {
            name: "callbacks",
            contents: runtime_callbacks(),
        });
    }
    if api_ir.has_async() {
        files.push(RuntimeFile {
            name: "async-rust-call",
            contents: runtime_async(),
        });
    }
    files.sort_by(|left, right| left.name.cmp(right.name));
    files
}

fn runtime_errors() -> String {
    concat!(
        "export class RustPanic extends Error {}\n",
        "export class AbortError extends Error {}\n",
        "export class UnexpectedRustCallError extends Error {}\n",
        "export class UnexpectedRustCallStatusCode extends Error {\n",
        "  readonly code: number;\n",
        "  constructor(code: number) { super(`Unexpected Rust call status ${code}`); this.code = code; }\n",
        "}\n"
    )
    .to_string()
}

fn runtime_ffi_types() -> String {
    concat!(
        "export interface RustBuffer { capacity: bigint; len: bigint; data: bigint; }\n",
        "export interface RustCallStatus { code: number; errorBuf?: Uint8Array; }\n",
        "export const CALL_SUCCESS = 0;\n",
        "export const CALL_ERROR = 1;\n",
        "export const CALL_UNEXPECTED_ERROR = 2;\n",
        "export const CALL_CANCELLED = 3;\n"
    )
    .to_string()
}

fn runtime_ffi_converters() -> String {
    concat!(
        "import util from '@ohos.util';\n",
        "\n",
        "export class ByteWriter {\n",
        "  private bytes: Array<number> = [];\n",
        "  writeU8(value: number): void { this.bytes.push(value & 0xff); }\n",
        "  writeI8(value: number): void { this.writeU8(value); }\n",
        "  writeU16(value: number): void { this.writeU8(value >>> 8); this.writeU8(value); }\n",
        "  writeI16(value: number): void { this.writeU16(value); }\n",
        "  writeU32(value: number): void { this.writeU8(value >>> 24); this.writeU8(value >>> 16); this.writeU8(value >>> 8); this.writeU8(value); }\n",
        "  writeI32(value: number): void { this.writeU32(value); }\n",
        "  writeU64(value: bigint | number): void { const v = BigInt(value); this.writeU32(Number((v >> 32n) & 0xffffffffn)); this.writeU32(Number(v & 0xffffffffn)); }\n",
        "  writeI64(value: bigint | number): void { this.writeU64(value); }\n",
        "  writeF32(value: number): void { const b = new ArrayBuffer(4); new DataView(b).setFloat32(0, value, false); this.writeBytes(new Uint8Array(b)); }\n",
        "  writeF64(value: number): void { const b = new ArrayBuffer(8); new DataView(b).setFloat64(0, value, false); this.writeBytes(new Uint8Array(b)); }\n",
        "  writeBytes(value: Uint8Array): void { for (let i = 0; i < value.length; i++) { this.writeU8(value[i]); } }\n",
        "  writeLengthPrefixedBytes(value: Uint8Array): void { this.writeI32(value.length); this.writeBytes(value); }\n",
        "  finish(): Uint8Array { return new Uint8Array(this.bytes); }\n",
        "}\n",
        "export class ByteReader {\n",
        "  private bytes: Uint8Array;\n",
        "  private offset: number = 0;\n",
        "  constructor(bytes: Uint8Array) { this.bytes = bytes; }\n",
        "  readU8(): number { return this.bytes[this.offset++]; }\n",
        "  readI8(): number { const v = this.readU8(); return v > 127 ? v - 256 : v; }\n",
        "  readU16(): number { return (this.readU8() << 8) | this.readU8(); }\n",
        "  readI16(): number { const v = this.readU16(); return v > 32767 ? v - 65536 : v; }\n",
        "  readU32(): number { return ((this.readU8() << 24) >>> 0) + (this.readU8() << 16) + (this.readU8() << 8) + this.readU8(); }\n",
        "  readI32(): number { const v = this.readU32(); return v > 2147483647 ? v - 4294967296 : v; }\n",
        "  readU64(): bigint { const high = BigInt(this.readU32()); const low = BigInt(this.readU32()); return (high << 32n) | low; }\n",
        "  readI64(): bigint { const high = BigInt(this.readU32()); const low = BigInt(this.readU32()); let v = (high << 32n) | low; if ((high & 0x80000000n) !== 0n) { v -= 1n << 64n; } return v; }\n",
        "  readF32(): number { const b = this.readBytes(4); return new DataView(b.buffer, b.byteOffset, b.byteLength).getFloat32(0, false); }\n",
        "  readF64(): number { const b = this.readBytes(8); return new DataView(b.buffer, b.byteOffset, b.byteLength).getFloat64(0, false); }\n",
        "  readBytes(length: number): Uint8Array { const v = this.bytes.slice(this.offset, this.offset + length); this.offset += length; return v; }\n",
        "  readLengthPrefixedBytes(): Uint8Array { return this.readBytes(this.readI32()); }\n",
        "}\n",
        "export class FfiConverterString {\n",
        "  static lower(value: string): Uint8Array { return new util.TextEncoder().encodeInto(value); }\n",
        "  static lift(value: Uint8Array): string { return util.TextDecoder.create('utf-8', { ignoreBOM: true }).decodeWithStream(value); }\n",
        "}\n",
        "export function writeUniffiTimestamp(writer: ByteWriter, value: Date): void {\n",
        "  const millisNumber = value.getTime();\n",
        "  if (!Number.isFinite(millisNumber)) { throw new Error('timestamp values must be valid Date instances.'); }\n",
        "  const milliseconds = BigInt(Math.trunc(millisNumber));\n",
        "  const negative = milliseconds < 0n;\n",
        "  const magnitude = negative ? -milliseconds : milliseconds;\n",
        "  const seconds = magnitude / 1000n;\n",
        "  const nanos = Number((magnitude % 1000n) * 1000000n);\n",
        "  writer.writeI64(negative ? -seconds : seconds);\n",
        "  writer.writeU32(nanos);\n",
        "}\n",
        "export function readUniffiTimestamp(reader: ByteReader): Date {\n",
        "  const seconds = reader.readI64();\n",
        "  const nanos = reader.readU32();\n",
        "  const magnitudeMs = (seconds < 0n ? -seconds : seconds) * 1000n + BigInt(Math.floor(nanos / 1000000));\n",
        "  return new Date(seconds < 0n ? -Number(magnitudeMs) : Number(magnitudeMs));\n",
        "}\n",
        "export function writeUniffiDuration(writer: ByteWriter, value: number): void {\n",
        "  if (!Number.isFinite(value) || value < 0 || value !== Math.trunc(value)) { throw new Error('duration values must be non-negative integer millisecond counts.'); }\n",
        "  const milliseconds = BigInt(value);\n",
        "  writer.writeU64(milliseconds / 1000n);\n",
        "  writer.writeU32(Number((milliseconds % 1000n) * 1000000n));\n",
        "}\n",
        "export function readUniffiDuration(reader: ByteReader): number {\n",
        "  const seconds = reader.readU64();\n",
        "  const nanos = reader.readU32();\n",
        "  return Number(seconds * 1000n) + nanos / 1000000;\n",
        "}\n",
        "export async function __arktsAwaitNative<T>(promise: Promise<T>): Promise<T> {\n",
        "  const value = await promise;\n",
        "  await Promise.resolve();\n",
        "  return value;\n",
        "}\n",
        "const UNIFFI_ERROR_HEX_PREFIX = 'UNIFFI_ERROR_HEX:';\n",
        "function __arktsErrorMessage(error: unknown): string {\n",
        "  if (error instanceof Error) { return error.message; }\n",
        "  return String(error);\n",
        "}\n",
        "function __arktsDecodeHexBytes(hex: string): Uint8Array {\n",
        "  if (hex.length % 2 !== 0) { throw new Error('invalid UniFFI error buffer encoding'); }\n",
        "  const bytes = new Uint8Array(hex.length / 2);\n",
        "  for (let i = 0; i < bytes.length; i += 1) {\n",
        "    const value = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);\n",
        "    if (Number.isNaN(value)) { throw new Error('invalid UniFFI error buffer encoding'); }\n",
        "    bytes[i] = value;\n",
        "  }\n",
        "  return bytes;\n",
        "}\n",
        "export function __arktsRethrowNativeError<T extends Error>(error: unknown, liftError: (bytes: Uint8Array) => T): never {\n",
        "  const message = __arktsErrorMessage(error);\n",
        "  const index = message.indexOf(UNIFFI_ERROR_HEX_PREFIX);\n",
        "  if (index >= 0) {\n",
        "    throw liftError(__arktsDecodeHexBytes(message.slice(index + UNIFFI_ERROR_HEX_PREFIX.length)));\n",
        "  }\n",
        "  throw error;\n",
        "}\n",
    )
    .to_string()
}

fn runtime_rust_call() -> String {
    concat!(
        "import { AbortError, RustPanic, UnexpectedRustCallError, UnexpectedRustCallStatusCode } from './errors';\n",
        "import { CALL_CANCELLED, CALL_ERROR, CALL_SUCCESS, CALL_UNEXPECTED_ERROR, RustCallStatus } from './ffi-types';\n",
        "export function checkRustCallStatus(status: RustCallStatus): void {\n",
        "  switch (status.code) {\n",
        "    case CALL_SUCCESS: return;\n",
        "    case CALL_ERROR: throw new UnexpectedRustCallError();\n",
        "    case CALL_UNEXPECTED_ERROR: throw new RustPanic('Rust panic');\n",
        "    case CALL_CANCELLED: throw new AbortError();\n",
        "    default: throw new UnexpectedRustCallStatusCode(status.code);\n",
        "  }\n",
        "}\n"
    )
    .to_string()
}

fn runtime_objects() -> String {
    "export interface UniffiObjectHandle { readonly handle: bigint; }\n".to_string()
}

fn runtime_callbacks() -> String {
    "export type CallbackHandle = bigint;\n".to_string()
}

fn runtime_async() -> String {
    "export type RustFutureHandle = bigint;\n".to_string()
}
