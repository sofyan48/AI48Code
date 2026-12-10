import { afterEach, expect, test } from 'bun:test'
import { benchmarkPrompt, commandFor, modelForAgent } from './agents.ts'

const originalAI48CodeCommand = process.env.BENCH_AI48CODE_CMD
const originalAI48CodeBin = process.env.BENCH_AI48CODE_BIN
const originalAI48CodeReasoning = process.env.BENCH_AI48CODE_REASONING
const originalGrokBuildCommand = process.env.BENCH_GROK_BUILD_CMD
const originalGrokBuildBin = process.env.BENCH_GROK_BUILD_BIN

afterEach(() => {
  if (originalAI48CodeCommand === undefined) {
    delete process.env.BENCH_AI48CODE_CMD
  } else {
    process.env.BENCH_AI48CODE_CMD = originalAI48CodeCommand
  }
  if (originalAI48CodeBin === undefined) {
    delete process.env.BENCH_AI48CODE_BIN
  } else {
    process.env.BENCH_AI48CODE_BIN = originalAI48CodeBin
  }
  if (originalAI48CodeReasoning === undefined) {
    delete process.env.BENCH_AI48CODE_REASONING
  } else {
    process.env.BENCH_AI48CODE_REASONING = originalAI48CodeReasoning
  }
  if (originalGrokBuildCommand === undefined) {
    delete process.env.BENCH_GROK_BUILD_CMD
  } else {
    process.env.BENCH_GROK_BUILD_CMD = originalGrokBuildCommand
  }
  if (originalGrokBuildBin === undefined) {
    delete process.env.BENCH_GROK_BUILD_BIN
  } else {
    process.env.BENCH_GROK_BUILD_BIN = originalGrokBuildBin
  }
})

test('default ai48code benchmark command pins the requested model', () => {
  delete process.env.BENCH_AI48CODE_CMD
  delete process.env.BENCH_AI48CODE_BIN

  const command = commandFor('ai48code', 'fix the fixture', 'openai/gpt-5.5')

  expect(command).toContain("-m 'openai/gpt-5.5'")
  expect(command).toContain("--reasoning-effort 'medium'")
  expect(command).toContain("'fix the fixture'")
})

test('ai48code benchmark command supports an explicit optimized binary', () => {
  delete process.env.BENCH_AI48CODE_CMD
  process.env.BENCH_AI48CODE_BIN = '/tmp/ai48code-release'

  const command = commandFor('ai48code', 'fix the fixture', 'openai/gpt-5.5')

  expect(command).toContain("'/tmp/ai48code-release'")
  expect(command).toContain("-m 'openai/gpt-5.5'")
  expect(command).toContain("--reasoning-effort 'medium'")
})

test('ai48code benchmark command supports a reasoning override', () => {
  delete process.env.BENCH_AI48CODE_CMD
  delete process.env.BENCH_AI48CODE_BIN
  process.env.BENCH_AI48CODE_REASONING = 'low'

  const command = commandFor('ai48code', 'fix the fixture', 'openai/gpt-5.5')

  expect(command).toContain("--reasoning-effort 'low'")
})

test('benchmark prompt asks agents to stop after concise validation summary', () => {
  const prompt = benchmarkPrompt('Fix the bug.')

  expect(prompt).toContain('When the task is complete, stop.')
  expect(prompt).toContain('Do not invoke package managers or one-off formatter installs')
  expect(prompt).toContain('After verification, give a final answer in at most two short lines')
  expect(prompt).toContain('Do not enumerate every edited file')
})

test('grok-build command uses always-approve and single prompt', () => {
  delete process.env.BENCH_GROK_BUILD_CMD
  process.env.BENCH_GROK_BUILD_BIN = '/tmp/grok'

  const command = commandFor('grok-build', 'fix the fixture', 'grok-4.5')

  expect(command).toContain("'/tmp/grok'")
  expect(command).toContain('--always-approve')
  expect(command).toContain("-m 'grok-4.5'")
  expect(command).toContain("-p 'fix the fixture'")
})

test('grok-build strips provider prefix from model id', () => {
  expect(modelForAgent('grok-build', 'xai/grok-4.5')).toBe('grok-4.5')
  expect(modelForAgent('grok-build', 'grok-4.5')).toBe('grok-4.5')
})

test('grok-build env cmd override uses hyphen-safe env key', () => {
  process.env.BENCH_GROK_BUILD_CMD = 'custom-grok -m {model} -p {prompt}'
  const command = commandFor('grok-build', 'hi', 'grok-4.5')
  expect(command).toContain('custom-grok')
  expect(command).toContain("-m 'grok-4.5'")
})
