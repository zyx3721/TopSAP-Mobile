export function init(dataDir: string): boolean;
export function close(): void;
export function call(command: string, argsJson: string): string;
export function pollEvent(timeoutMs: number): string | null;
export function attachVpn(): number;
export function attachVpnFailed(message: string): void;
export function uplink(packet: ArrayBuffer): number;
export function downlinkWait(timeoutMs: number): ArrayBuffer | null;

declare const topsap: {
  init: (dataDir: string) => boolean;
  close: () => void;
  call: (command: string, argsJson: string) => string;
  pollEvent: (timeoutMs: number) => string | null;
  attachVpn: () => number;
  attachVpnFailed: (message: string) => void;
  uplink: (packet: ArrayBuffer) => number;
  downlinkWait: (timeoutMs: number) => ArrayBuffer | null;
};

export default topsap;
