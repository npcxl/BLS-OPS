/**
 * 增量 SHA-256。
 *
 * # 为什么不用 `crypto.subtle.digest`
 *
 * `subtle.digest` 只接受**整份** `ArrayBuffer`：要算一个 2 GB 附件的哈希，就得
 * 先把 2 GB 读进内存 —— 这正是大附件上传最怕的事。这里实现一个按块喂数据的
 * 增量版本，上传时每读一块算一块，内存里始终只有一个块。
 *
 * 纯 TypeScript 实现（不依赖 WebView 是否支持 `DigestStream`），Node 与
 * Windows / macOS 的 WebView 行为一致；测试用 `node:crypto` 交叉校验。
 */
import type { AttachmentSource } from "./payload";

/** SHA-256 轮常量。 */
const K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

function rotr(value: number, bits: number): number {
  return ((value >>> bits) | (value << (32 - bits))) >>> 0;
}

/** 可按块喂数据的 SHA-256。 */
export class Sha256Digest {
  private readonly state = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  private readonly block = new Uint8Array(64);
  private readonly schedule = new Uint32Array(64);
  private blockLength = 0;
  private totalBytes = 0;
  private finalized = false;

  /** 追加一块数据（可反复调用，块边界与内部 64 字节边界无关）。 */
  update(chunk: Uint8Array): this {
    if (this.finalized) throw new Error("SHA-256 已结束，不能继续写入");
    this.totalBytes += chunk.length;
    let offset = 0;
    if (this.blockLength > 0) {
      const need = 64 - this.blockLength;
      const take = Math.min(need, chunk.length);
      this.block.set(chunk.subarray(0, take), this.blockLength);
      this.blockLength += take;
      offset = take;
      if (this.blockLength === 64) {
        this.compress(this.block, 0);
        this.blockLength = 0;
      }
    }
    while (offset + 64 <= chunk.length) {
      this.compress(chunk, offset);
      offset += 64;
    }
    if (offset < chunk.length) {
      this.block.set(chunk.subarray(offset), 0);
      this.blockLength = chunk.length - offset;
    }
    return this;
  }

  /** 结束并返回小写十六进制摘要（只能调用一次）。 */
  hex(): string {
    if (this.finalized) throw new Error("SHA-256 已结束，不能重复取摘要");
    this.finalized = true;
    const bitLength = this.totalBytes * 8;
    const high = Math.floor(bitLength / 0x100000000) >>> 0;
    const low = bitLength >>> 0;

    const tail = new Uint8Array(this.blockLength < 56 ? 64 : 128);
    tail.set(this.block.subarray(0, this.blockLength), 0);
    tail[this.blockLength] = 0x80;
    const view = new DataView(tail.buffer);
    view.setUint32(tail.length - 8, high, false);
    view.setUint32(tail.length - 4, low, false);
    for (let offset = 0; offset < tail.length; offset += 64) this.compress(tail, offset);

    let out = "";
    for (const word of this.state) out += word.toString(16).padStart(8, "0");
    return out;
  }

  private compress(data: Uint8Array, offset: number): void {
    const w = this.schedule;
    for (let i = 0; i < 16; i += 1) {
      const at = offset + i * 4;
      w[i] =
        ((data[at] << 24) | (data[at + 1] << 16) | (data[at + 2] << 8) | data[at + 3]) >>> 0;
    }
    for (let i = 16; i < 64; i += 1) {
      const x = w[i - 15];
      const y = w[i - 2];
      const s0 = (rotr(x, 7) ^ rotr(x, 18) ^ (x >>> 3)) >>> 0;
      const s1 = (rotr(y, 17) ^ rotr(y, 19) ^ (y >>> 10)) >>> 0;
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) >>> 0;
    }

    let a = this.state[0];
    let b = this.state[1];
    let c = this.state[2];
    let d = this.state[3];
    let e = this.state[4];
    let f = this.state[5];
    let g = this.state[6];
    let h = this.state[7];

    for (let i = 0; i < 64; i += 1) {
      const s1 = (rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)) >>> 0;
      const ch = ((e & f) ^ (~e & g)) >>> 0;
      const t1 = (h + s1 + ch + K[i] + w[i]) >>> 0;
      const s0 = (rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)) >>> 0;
      const maj = ((a & b) ^ (a & c) ^ (b & c)) >>> 0;
      const t2 = (s0 + maj) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + t1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (t1 + t2) >>> 0;
    }

    this.state[0] = (this.state[0] + a) >>> 0;
    this.state[1] = (this.state[1] + b) >>> 0;
    this.state[2] = (this.state[2] + c) >>> 0;
    this.state[3] = (this.state[3] + d) >>> 0;
    this.state[4] = (this.state[4] + e) >>> 0;
    this.state[5] = (this.state[5] + f) >>> 0;
    this.state[6] = (this.state[6] + g) >>> 0;
    this.state[7] = (this.state[7] + h) >>> 0;
  }
}

/** 一块的默认大小：与上传块一致，保证"算哈希"和"写服务器"是同一批字节。 */
export const HASH_CHUNK_BYTES = 1024 * 1024;

export interface SourceHash {
  sha256: string;
  /** 真正喂进哈希的字节数（读取提前结束时小于 `source.total`）。 */
  bytes: number;
}

/**
 * 流式算一份附件来源的 SHA-256。
 *
 * 只按块读：任何时刻内存里最多 `chunkBytes` 字节，不把大文件整份读进前端。
 */
export async function hashSource(
  source: AttachmentSource,
  chunkBytes = HASH_CHUNK_BYTES,
): Promise<SourceHash> {
  const digest = new Sha256Digest();
  let offset = 0;
  while (offset < source.total) {
    const chunk = await source.read(offset, chunkBytes);
    if (chunk.length === 0) break;
    digest.update(chunk);
    offset += chunk.length;
  }
  return { sha256: digest.hex(), bytes: offset };
}
