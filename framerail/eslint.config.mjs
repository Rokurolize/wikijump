import js from "@eslint/js"
import svelte from "eslint-plugin-svelte"
import globals from "globals"
import parser from "svelte-eslint-parser"
import ts from "typescript-eslint"
import { tsdocPlugin } from "../scripts/tsdoc-lint.mjs"

import { defineConfig, globalIgnores } from "eslint/config"

export default defineConfig(
  js.configs.recommended,
  {
    rules: {
      "no-empty": ["error", { allowEmptyCatch: true }],
      eqeqeq: "error",
      yoda: "error",
      "prefer-rest-params": "error",
      "prefer-spread": "error",
      "symbol-description": "error",
      "prefer-numeric-literals": "error",
      "prefer-template": "error",
      "no-useless-rename": "error",
      "no-useless-computed-key": "error",
      "no-useless-concat": "error",
      "no-undef-init": "error",
      "no-throw-literal": "error",
      "default-case-last": "error",
      "prefer-arrow-callback": ["error", { allowNamedFunctions: true }],
      "no-alert": "error",
      "no-caller": "error",
      "no-eval": "error",
      "no-implied-eval": "error",
      "no-var": "error",
      "no-script-url": "error",
      "no-lonely-if": "warn",
      "no-unneeded-ternary": "warn",
      "operator-assignment": "warn",
      "prefer-exponentiation-operator": "warn",
      curly: ["warn", "multi-line"],

      // this rule interferes with setting bindable component prop in svelte
      "no-useless-assignment": "warn"
    }
  },
  ts.configs.recommended,
  {
    files: ["**/*.ts"],
    plugins: {
      tsdoc: tsdocPlugin
    },
    rules: {
      "tsdoc/syntax": "warn"
    }
  },
  {
    rules: {
      "@typescript-eslint/no-for-in-array": "error",
      "@typescript-eslint/prefer-optional-chain": "error",
      "@typescript-eslint/prefer-regexp-exec": "error",
      "@typescript-eslint/no-import-type-side-effects": "error",
      "no-useless-constructor": "off",
      "@typescript-eslint/no-useless-constructor": "error",
      "@typescript-eslint/unbound-method": "error",
      "@typescript-eslint/triple-slash-reference": ["error", { types: "prefer-import" }],
      "@typescript-eslint/adjacent-overload-signatures": "warn",
      "@typescript-eslint/array-type": "warn",
      "@typescript-eslint/no-inferrable-types": "warn",
      "@typescript-eslint/consistent-indexed-object-style": "warn",
      "@typescript-eslint/no-confusing-non-null-assertion": "warn",
      "@typescript-eslint/class-literal-property-style": ["warn", "fields"],
      "@typescript-eslint/consistent-type-exports": [
        "warn",
        { fixMixedExportsWithInlineTypeSpecifier: true }
      ],

      "@typescript-eslint/ban-ts-comment": "off",

      "@typescript-eslint/no-explicit-any": "warn",
      "@typescript-eslint/no-unused-vars": "warn"
    }
  },
  ...svelte.configs.recommended,
  {
    // eslint-plugin-svelte 3.x crashes on the scope data of eslint 10 for plain
    // JavaScript files. Core `no-inner-declarations` covers the same check.
    rules: {
      "svelte/no-inner-declarations": "off",
      // eslint-plugin-svelte 3.23 reports svelte-ignore comments as unused even when the
      // compiler still needs them (valid-compile), so this rule is off.
      "svelte/no-unused-svelte-ignore": "off"
    }
  },
  {
    files: ["**/*.svelte"],
    rules: {
      "svelte/valid-compile": "error",
      "svelte/no-target-blank": "error",

      "svelte/require-store-callbacks-use-set-param": "warn",
      "svelte/button-has-type": "warn",
      "svelte/no-at-debug-tags": "warn",
      "svelte/no-reactive-functions": "warn",
      "svelte/no-reactive-literals": "warn",
      "svelte/no-unused-svelte-ignore": "warn",
      "svelte/no-useless-mustaches": "warn",
      "svelte/derived-has-same-inputs-outputs": "warn",
      "svelte/html-self-closing": "warn",
      "svelte/no-extra-reactive-curlies": "warn",
      "svelte/prefer-style-directive": "warn",
      "svelte/shorthand-attribute": "warn",
      "svelte/shorthand-directive": "warn",
      // Attribute order is compatibility-visible in byte-level Wikidot SSR fixtures.
      "svelte/sort-attributes": "off",
      "svelte/spaced-html-comment": "warn",

      // Bindable props are observable by their parent even when not read again locally.
      "no-useless-assignment": "off",
      "svelte/no-at-html-tags": "off"
    }
  },
  {
    languageOptions: {
      globals: {
        ...globals.browser,
        ...globals.node,
        ...globals.es2026
      },

      parser: ts.parser,
      ecmaVersion: "latest",
      sourceType: "module",

      parserOptions: {
        projectService: true,
        extraFileExtensions: [".svelte"]
      }
    }
  },
  [
    globalIgnores([
      "**/node_modules/**/*",
      ".desloppify/**/*",
      "./build/**/*",
      "./svelte-kit/**/*",
      "./package/**/*",
      "playwright-report/**/*",
      "test-results/**/*",
      "**/vendor/**/*",
      "**/.DS_Store",
      "**/node_modules",
      "build",
      ".svelte-kit",
      "package",
      "**/.env",
      "**/.env.*",
      "!**/.env.example",
      "**/pnpm-lock.yaml",
      "**/package-lock.json",
      "**/yarn.lock"
    ]),

    {
      files: ["**/*.js", "**/*.cjs"],

      languageOptions: {
        ecmaVersion: "latest",
        sourceType: "script",

        parserOptions: {
          createDefaultProgram: true
        }
      },

      rules: {
        "@typescript-eslint/no-require-imports": "off"
      }
    },
    {
      files: ["static/wikidot/scripts/tabview-compat.js"],

      languageOptions: ts.configs.disableTypeChecked.languageOptions,
      rules: ts.configs.disableTypeChecked.rules
    },
    {
      files: ["**/*.svelte"],

      languageOptions: {
        parser,
        ecmaVersion: 5,
        sourceType: "script",

        parserOptions: {
          parser: ts.parser
        }
      }
    }
  ]
)
