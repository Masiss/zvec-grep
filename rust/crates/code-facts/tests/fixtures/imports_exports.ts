import defaultThing, { readFile as loadFile, writeFile } from './files';
import * as util from './util';

export const MAX_SIZE: number = 1024;

export function formatName(input: string): string {
  const trimmed = input.trim();
  return `${trimmed}`;
}

export function saveAll(items: string[]): number {
  let count = 0;
  for (const item of items) {
    writeFile(item, util.normalize(item));
    count += 1;
  }
  return count;
}

export { loadFile as read };
export default formatName;
