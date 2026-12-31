var __defProp = Object.defineProperty;
var __getOwnPropNames = Object.getOwnPropertyNames;
var __getOwnPropDesc = Object.getOwnPropertyDescriptor;
var __hasOwnProp = Object.prototype.hasOwnProperty;
function __accessProp(key) {
  return this[key];
}
var __toCommonJS = (from) => {
  var entry = (__moduleCache ??= new WeakMap).get(from), desc;
  if (entry)
    return entry;
  entry = __defProp({}, "__esModule", { value: true });
  if (from && typeof from === "object" || typeof from === "function") {
    for (var key of __getOwnPropNames(from))
      if (!__hasOwnProp.call(entry, key))
        __defProp(entry, key, {
          get: __accessProp.bind(from, key),
          enumerable: !(desc = __getOwnPropDesc(from, key)) || desc.enumerable
        });
  }
  __moduleCache.set(from, entry);
  return entry;
};
var __moduleCache;
var __returnValue = (v) => v;
function __exportSetter(name, newValue) {
  this[name] = __returnValue.bind(null, newValue);
}
var __export = (target, all) => {
  for (var name in all)
    __defProp(target, name, {
      get: all[name],
      enumerable: true,
      configurable: true,
      set: __exportSetter.bind(all, name)
    });
};

// src/index.ts
var exports_src = {};
__export(exports_src, {
  default: () => src_default
});
module.exports = __toCommonJS(exports_src);
var import_api = require("@cortex.md/api");
// manifest.json
var manifest_default = {
  id: "smart-typography",
  name: "Smart Typography",
  version: "0.1.0",
  minAppVersion: "0.1.1",
  author: "Cortex Team",
  description: "Shows real dashes, arrows, ellipses and symbols while you type, and can apply them to the file.",
  icon: "type",
  main: "dist/index.js",
  permissions: ["editor:read", "vault:read", "vault:write", "notifications"],
  screenshots: ["https://raw.githubusercontent.com/cortex-md/smart-typography/main/screenshots/01-live-preview.png", "https://raw.githubusercontent.com/cortex-md/smart-typography/main/screenshots/03-command.png", "https://raw.githubusercontent.com/cortex-md/smart-typography/main/screenshots/02-settings.png"]
};

// src/rules.ts
var arrows = {
  "<->": "↔",
  "<-": "←",
  "->": "→",
  "=>": "⇒"
};
var symbols = {
  "(c)": "©",
  "(r)": "®",
  "(tm)": "™"
};
var typographyRules = [
  {
    id: "em-dash",
    group: "dashes",
    pattern: "(?<=[\\p{L}\\p{N} ])--(?=[\\p{L}\\p{N} ])",
    flags: "u",
    replace: () => "—"
  },
  {
    id: "ellipsis",
    group: "ellipsis",
    pattern: "(?<!\\.)\\.\\.\\.(?!\\.)",
    replace: () => "…"
  },
  {
    id: "arrows",
    group: "arrows",
    pattern: "<->|(?<![<!-])<-(?!-)|(?<![-<])->|(?<![=<>!])=>",
    replace: (match) => arrows[match] ?? match
  },
  {
    id: "symbols",
    group: "symbols",
    pattern: "\\((?:c|r|tm)\\)",
    flags: "i",
    replace: (match) => symbols[match.toLowerCase()] ?? match
  }
];
var fence = /^\s{0,3}(`{3,}|~{3,})/;
var inlineCode = /(`+)[\s\S]*?\1/g;
function transformText(text, rules) {
  let output = text;
  for (const rule of rules) {
    const flags = new Set(`${rule.flags ?? ""}g`);
    output = output.replace(new RegExp(rule.pattern, [...flags].join("")), rule.replace);
  }
  return output;
}
function transformLine(line, rules) {
  let result = "";
  let last = 0;
  for (const match of line.matchAll(inlineCode)) {
    result += transformText(line.slice(last, match.index), rules) + match[0];
    last = match.index + match[0].length;
  }
  return result + transformText(line.slice(last), rules);
}
function applyTypography(markdown, groups) {
  const rules = typographyRules.filter((rule) => groups.has(rule.group));
  const lines = markdown.split(`
`);
  let openFence = null;
  let inFrontmatter = lines[0]?.trim() === "---";
  let changes = 0;
  const output = lines.map((line, index) => {
    if (inFrontmatter) {
      if (index > 0 && line.trim() === "---")
        inFrontmatter = false;
      return line;
    }
    const fenceMatch = line.match(fence);
    if (fenceMatch?.[1]) {
      const marker = fenceMatch[1];
      if (!openFence)
        openFence = marker;
      else if (marker[0] === openFence[0] && marker.length >= openFence.length)
        openFence = null;
      return line;
    }
    if (openFence || /^( {4}|\t)(?!\s*(?:[-*+]|\d+[.)])\s)/.test(line))
      return line;
    const next = transformLine(line, rules);
    if (next !== line)
      changes += 1;
    return next;
  });
  return { markdown: output.join(`
`), changedLines: changes };
}

// src/index.ts
var groups = ["dashes", "ellipsis", "arrows", "symbols"];
function targetPath(payload, activePath) {
  const context = payload;
  if (context?.location === "file" || context?.location === "editor") {
    return context.filePath ?? activePath;
  }
  return activePath;
}
var src_default = import_api.definePlugin({
  manifest: manifest_default,
  settings: {
    dashes: {
      type: "boolean",
      label: "Dashes",
      description: "Show -- between words as an em dash (—).",
      default: true
    },
    ellipsis: {
      type: "boolean",
      label: "Ellipsis",
      description: "Show ... as an ellipsis (…).",
      default: true
    },
    arrows: {
      type: "boolean",
      label: "Arrows",
      description: "Show ->, <-, <-> and => as →, ←, ↔ and ⇒.",
      default: true
    },
    symbols: {
      type: "boolean",
      label: "Symbols",
      description: "Show (c), (r) and (tm) as ©, ® and ™.",
      default: true
    }
  },
  contributes: {
    markdown: {
      inline: typographyRules.map((rule) => ({
        id: rule.id,
        pattern: rule.pattern,
        flags: rule.flags,
        when: rule.group,
        replacement: {
          type: "text",
          content: (match) => rule.replace(match[0])
        }
      }))
    },
    commands: [
      {
        id: "apply-to-note",
        label: "Smart Typography: Apply to this note",
        icon: "type",
        run: async (ctx, payload) => {
          const path = targetPath(payload, ctx.editor.getActiveFilePath());
          if (!path?.endsWith(".md")) {
            ctx.ui.showNotice("Open a Markdown note first.");
            return;
          }
          const settings = ctx.settings.getAll();
          const enabled = new Set(groups.filter((group) => settings[group]));
          if (enabled.size === 0) {
            ctx.ui.showNotice("Every Smart Typography rule is turned off.");
            return;
          }
          const result = applyTypography(await ctx.vault.readFile(path), enabled);
          if (result.changedLines === 0) {
            ctx.ui.showNotice("Nothing to replace in this note.");
            return;
          }
          await ctx.vault.writeFile(path, result.markdown);
          ctx.ui.showNotice(`Applied smart typography to ${result.changedLines} ${result.changedLines === 1 ? "line" : "lines"}.`);
        }
      }
    ],
    contextMenuItems: [
      {
        id: "apply-to-file",
        label: "Apply smart typography",
        icon: "type",
        location: "file",
        command: "apply-to-note"
      }
    ]
  }
});
