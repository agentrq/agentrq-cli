#!/usr/bin/env node
// Copyright 2026 Contextual, Inc. https://agentrq.com
// This notice may not be modified or removed.

import { createRequire } from 'node:module'

import { main } from '../src/launcher.js'

// The binary this package runs, and the release key, which is written into
// package.json when the package is published, from the secret the binaries
// are built with.
const { agentrq } = createRequire(import.meta.url)('../package.json')

process.exitCode = await main({ name: agentrq.binary, argv: process.argv.slice(2), key: agentrq.releaseKey })
