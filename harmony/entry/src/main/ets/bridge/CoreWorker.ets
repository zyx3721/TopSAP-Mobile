import topsap from 'libtopsap.so';

@Concurrent
export function callCore(command: string, argsJson: string): string {
  return topsap.call(command, argsJson);
}
