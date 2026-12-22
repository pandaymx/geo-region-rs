import type {
  AnalyzeOptions,
  AnalyzedRoute,
  ContourFeatureCollection,
  ElevationGridInput,
  KalmanOptions,
  KalmanResult,
  SimplifyOptions,
  SimplifyResult,
  SnapResult,
  TrackSourceFormat,
} from './types';

interface QxgGpxWasmExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  qxg_gpx_alloc(len: number): number;
  qxg_gpx_free(ptr: number, len: number): void;
  qxg_gpx_result_ptr(): number;
  qxg_gpx_result_len(): number;
  qxg_gpx_error_ptr(): number;
  qxg_gpx_error_len(): number;
  qxg_gpx_version_ptr(): number;
  qxg_gpx_version_len(): number;
  qxg_gpx_analyze(inputPtr: number, inputLen: number, optsPtr: number, optsLen: number): number;
  qxg_gpx_simplify(inputPtr: number, inputLen: number, optsPtr: number, optsLen: number): number;
  qxg_gpx_kalman(inputPtr: number, inputLen: number, optsPtr: number, optsLen: number): number;
  qxg_gpx_contours(gridPtr: number, gridLen: number, intervalMeters: number): number;
  qxg_gpx_convert(inputPtr: number, inputLen: number, fmtPtr: number, fmtLen: number): number;
  qxg_gpx_snap(
    trackPtr: number,
    trackLen: number,
    refPtr: number,
    refLen: number,
    maxSnapMeters: number,
  ): number;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8');

export class QxgGpxEngine {
  private readonly exports: QxgGpxWasmExports;

  private constructor(exports: QxgGpxWasmExports) {
    this.exports = exports;
  }

  /**
   * Instantiate directly from raw `.wasm` bytes (works in Browser, Bun, and Node).
   */
  static async fromBytes(bytes: BufferSource): Promise<QxgGpxEngine> {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new QxgGpxEngine(instance.exports as QxgGpxWasmExports);
  }

  /**
   * Instantiate from a URL/fetch response (recommended in browser environments).
   */
  static async fromUrl(url: string | URL): Promise<QxgGpxEngine> {
    const res = await fetch(url);
    if (!res.ok) {
      throw new Error(`Failed to fetch WASM module: ${res.status} ${res.statusText}`);
    }
    const bytes = await res.arrayBuffer();
    return QxgGpxEngine.fromBytes(bytes);
  }

  private withUtf8<T>(text: string, fn: (ptr: number, len: number) => T): T {
    const encoded = encoder.encode(text);
    const len = encoded.byteLength;
    const ptr = this.exports.qxg_gpx_alloc(len);
    try {
      if (len > 0) {
        new Uint8Array(this.exports.memory.buffer, ptr, len).set(encoded);
      }
      return fn(ptr, len);
    } finally {
      this.exports.qxg_gpx_free(ptr, len);
    }
  }

  private readSlice(ptr: number, len: number): string {
    if (len === 0) return '';
    return decoder.decode(new Uint8Array(this.exports.memory.buffer, ptr, len));
  }

  private unwrapResult(rc: number): string {
    if (rc !== 0) {
      const msg = this.readSlice(this.exports.qxg_gpx_error_ptr(), this.exports.qxg_gpx_error_len());
      throw new Error(msg || `qxg-gpx WASM error (code ${rc})`);
    }
    return this.readSlice(this.exports.qxg_gpx_result_ptr(), this.exports.qxg_gpx_result_len());
  }

  get version(): string {
    return this.readSlice(this.exports.qxg_gpx_version_ptr(), this.exports.qxg_gpx_version_len());
  }

  analyze(trackText: string, options: AnalyzeOptions = {}): AnalyzedRoute {
    const optsJson = JSON.stringify(options);
    const raw = this.withUtf8(trackText, (ip, il) =>
      this.withUtf8(optsJson, (op, ol) => this.unwrapResult(this.exports.qxg_gpx_analyze(ip, il, op, ol))),
    );
    return JSON.parse(raw) as AnalyzedRoute;
  }

  simplify(trackText: string, options: SimplifyOptions = {}): SimplifyResult {
    const optsJson = JSON.stringify(options);
    const raw = this.withUtf8(trackText, (ip, il) =>
      this.withUtf8(optsJson, (op, ol) => this.unwrapResult(this.exports.qxg_gpx_simplify(ip, il, op, ol))),
    );
    return JSON.parse(raw) as SimplifyResult;
  }

  kalman(trackText: string, options: KalmanOptions = {}): KalmanResult {
    const optsJson = JSON.stringify(options);
    const raw = this.withUtf8(trackText, (ip, il) =>
      this.withUtf8(optsJson, (op, ol) => this.unwrapResult(this.exports.qxg_gpx_kalman(ip, il, op, ol))),
    );
    return JSON.parse(raw) as KalmanResult;
  }

  contours(grid: ElevationGridInput | string, intervalMeters = 100): ContourFeatureCollection {
    const gridJson = typeof grid === 'string' ? grid : JSON.stringify(grid);
    const raw = this.withUtf8(gridJson, (gp, gl) =>
      this.unwrapResult(this.exports.qxg_gpx_contours(gp, gl, intervalMeters)),
    );
    return JSON.parse(raw) as ContourFeatureCollection;
  }

  convert(trackText: string, targetFormat: TrackSourceFormat): string {
    return this.withUtf8(trackText, (ip, il) =>
      this.withUtf8(targetFormat, (fp, fl) =>
        this.unwrapResult(this.exports.qxg_gpx_convert(ip, il, fp, fl)),
      ),
    );
  }

  snap(trackText: string, referenceText: string, maxSnapMeters = 50): SnapResult {
    const raw = this.withUtf8(trackText, (tp, tl) =>
      this.withUtf8(referenceText, (rp, rl) =>
        this.unwrapResult(this.exports.qxg_gpx_snap(tp, tl, rp, rl, maxSnapMeters)),
      ),
    );
    return JSON.parse(raw) as SnapResult;
  }
}
