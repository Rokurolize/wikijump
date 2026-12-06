import assert from "node:assert/strict"
import test from "node:test"

import { isSiteLocalFileSource } from "../src/lib/site-icon-source.ts"
import { isGoogleAnalyticsProfile } from "../src/lib/site-settings.ts"
import {
  areSupportedUserInterfaceLocales,
  isSupportedUserInterfaceLocale
} from "../src/lib/user-interface-locales.ts"

test("isGoogleAnalyticsProfile accepts only a canonical UA profile id", () => {
  assert.equal(isGoogleAnalyticsProfile("UA-123-4"), true)
  for (const value of ["UA-123-4 ", "UA-123-4\n", "ua-123-4", "G-ABC123", 42, null]) {
    assert.equal(isGoogleAnalyticsProfile(value), false, JSON.stringify(value))
  }
})

test("isGoogleAnalyticsProfile rejects every trailing whitespace form", () => {
  for (const value of ["UA-123-4\t", "UA-123-4\r", "UA-123-4\n\n", "UA-123-4 "]) {
    assert.equal(isGoogleAnalyticsProfile(value), false, JSON.stringify(value))
  }
})

test("isSiteLocalFileSource accepts only absolute local file paths", () => {
  assert.equal(isSiteLocalFileSource("/local--files/a/b.png"), true)
  for (const source of [
    "/local--files/",
    "/local--files/a?x=1",
    "/local--files/a#f",
    "/local--files/../x",
    "https://x/local--files/a"
  ]) {
    assert.equal(isSiteLocalFileSource(source), false, source)
  }
})

test("isSiteLocalFileSource applies URL normalization before checking the prefix", () => {
  assert.equal(isSiteLocalFileSource("/local--files/./a"), true)
  assert.equal(isSiteLocalFileSource("/local--files/a/../b.png"), true)
  assert.equal(isSiteLocalFileSource("/local--files/.."), false)
  assert.equal(isSiteLocalFileSource("/local--files/a?"), true)
  assert.equal(isSiteLocalFileSource("/local--files/a#"), true)
})

test("isSupportedUserInterfaceLocale matches the frozen locale list exactly", () => {
  assert.equal(isSupportedUserInterfaceLocale("en"), true)
  assert.equal(isSupportedUserInterfaceLocale("zh-Hans"), true)
  assert.equal(isSupportedUserInterfaceLocale("zh-hans"), false)
  assert.equal(isSupportedUserInterfaceLocale("de"), false)
})

test("areSupportedUserInterfaceLocales requires a non-empty all-supported list", () => {
  assert.equal(areSupportedUserInterfaceLocales([]), false)
  assert.equal(areSupportedUserInterfaceLocales(["en", "ja"]), true)
  assert.equal(areSupportedUserInterfaceLocales(["en", "xx"]), false)
  assert.equal(areSupportedUserInterfaceLocales(["zh-Hans"]), true)
  assert.equal(areSupportedUserInterfaceLocales(["en", "zh-hans"]), false)
})
