// Numeric -> UUID conversion for `cargo run --locked --example convert-current
// -- OLD.git NEW.git`. Requires Node.js 22+. Read and write only private pipes.
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';

// A parked template may end mid-expression. Consume complete tokens, not a
// whole-document parse: never rewrite text inside quoted values, comments or raw
// blocks, and leave an unfinished token (whose contents are ambiguous) alone.
function remapIncludes(body, uuid) {
  const open = /{#|{%|{{/g;
  const block = /(?:"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|[^"'%]|%(?!}))*%}/y;
  const expr = /(?:"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|[^"'}]|}(?!}))*}}/y;
  const rawEnd = /{%[-+~]?\s*endraw\s*[-+~]?%}/g;
  let start = 0, result = '', token;
  while ((token = open.exec(body))) {
    if (token[0] === '{#') {
      const comment = /{#|#}/g;
      comment.lastIndex = open.lastIndex;
      let depth = 1, delimiter;
      while (depth && (delimiter = comment.exec(body))) depth += delimiter[0] === '{#' ? 1 : -1;
      if (depth) break;
      open.lastIndex = comment.lastIndex;
      continue;
    }
    const end = token[0] === '{%' ? block : expr;
    end.lastIndex = open.lastIndex;
    const tag = end.exec(body);
    if (!tag) break;
    open.lastIndex = end.lastIndex;
    if (end === expr) continue;
    if (/^[-+~]?\s*raw\s*[-+~]?%}$/.test(tag[0])) {
      rawEnd.lastIndex = open.lastIndex;
      if (!rawEnd.exec(body)) break;
      open.lastIndex = rawEnd.lastIndex;
      continue;
    }
    const include = /^(\s*include\s*")([0-9]+)"\s*%}$/.exec(tag[0]);
    if (include) {
      const id = BigInt(include[2]);
      if (id > 0xffffffffffffffffn) continue; // Was never a valid u64 reference.
      const pos = tag.index + include[1].length;
      result += body.slice(start, pos) + uuid(id);
      start = pos + include[2].length;
    }
  }
  return result + body.slice(start);
}

function convert(collection) {
  if (typeof collection.next_id !== 'bigint') throw Error('Not a numeric-ID collection');
  const ids = new Map();
  function uuid(id) {
    if (id === null) return null;
    const key = String(id);
    if (!/^[0-9]+$/.test(key)) throw Error('Invalid numeric reference');
    if (!ids.has(key)) ids.set(key, randomUUID());
    return ids.get(key);
  }
  function item(value, project) {
    const field = project ? 'parent' : 'project';
    value[field] = uuid(value[field] ?? null);
    if (!project && value.expand_on_copy) value.body = remapIncludes(value.body, uuid);
    return value;
  }
  for (const field of ['projects', 'snippets']) {
    collection[field] = Object.fromEntries(Object.entries(collection[field]).map(([id, value]) =>
      [uuid(id), item(value, field === 'projects')]));
  }
  if (collection.draft) {
    const project = Object.hasOwn(collection.draft, 'Project');
    const document = project ? collection.draft.Project : collection.draft.Snippet;
    document[0] = uuid(document[0]);
    item(document[1], project);
  }
  delete collection.next_id;
  delete collection.deleted_projects; // Their pre-deletion commits belong only to the source.
  return collection;
}

try {
  // Preserve exact u64 IDs and i64 modification times, even above 2^53.
  const data = JSON.parse(readFileSync(0, 'utf8'), (_, v, ctx) =>
    typeof v === 'number' ? BigInt(ctx.source) : v);
  process.stdout.write(JSON.stringify(convert(data), (_, v) =>
    typeof v === 'bigint' ? JSON.rawJSON(v.toString()) : v));
} catch {
  console.error('Conversion failed: expected a numeric-ID collection and Node.js 22 or newer.');
  process.exitCode = 1;
}
