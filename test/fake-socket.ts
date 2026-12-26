import { decodePacket, encodeMessage, encodeTransforms } from '../network-protocol.js';
import type { NetworkTransform } from '../network-protocol.js';

export type Message = Record<string, unknown>;

/**
 * Plays the server at the other end of a socket. As a real one, it keeps what is about a scene until the game
 * says that it has the scene.
 */
export class FakeSocket {
  readyState = 0;
  sent: Message[] = [];
  transforms: NetworkTransform[] = [];
  onopen?: () => void;
  onmessage?: (event: { data: Uint8Array }) => void;
  onclose?: (event: { reason: string }) => void;
  private kept: Uint8Array[] | null = null;

  constructor(readonly url: string) {}

  open(): void {
    this.readyState = 1;
    this.onopen?.();
  }
  send(packet: Uint8Array): void {
    const { message, transforms } = decodePacket(packet);
    if (message) this.sent.push(message);
    else this.transforms.push(...(transforms ?? []));
    if (message?.t !== 'entered') return;
    const kept = this.kept ?? [];
    this.kept = null;
    queueMicrotask(() => kept.forEach((data) => this.deliver(data)));
  }
  say(...messages: Message[]): void {
    for (const message of messages) {
      if (message['t'] === 'scene') this.kept = null; // nobody has to hear of the one before
      this.deliver(encodeMessage(message as never));
      if (message['t'] === 'welcome' || message['t'] === 'scene') this.kept = [];
    }
  }
  deliver(data: Uint8Array): void {
    if (this.kept) this.kept.push(data);
    else this.onmessage?.({ data });
  }
  move(time: number, ...transforms: NetworkTransform[]): void {
    for (const data of encodeTransforms(time, transforms)) this.deliver(data);
  }
  close(reason = ''): void {
    if (this.readyState === 3) return;
    this.readyState = 3;
    this.onclose?.({ reason });
  }
  last(type: string): Message | undefined {
    return this.sent.findLast(({ t }) => t === type);
  }
}
