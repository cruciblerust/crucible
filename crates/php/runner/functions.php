<?php

declare(strict_types=1);

// The test API a .crucible.md file calls, in the global namespace where the
// file's code expects it. Each function hands its call to the file being read.

use Crucible2\Runner\ArchCall;
use Crucible2\Runner\Expectation;
use Crucible2\Runner\Registry;
use Crucible2\Runner\Running;
use Crucible2\Runner\TestCall;
use Crucible2\Runner\UsesCall;

function it(string $description, ?Closure $closure = null): TestCall
{
    return Registry::current()->test('it ' . $description, $closure);
}

/**
 * With no description, the running test's case, for a helper outside the test's closure: `test()->post(...)`.
 *
 * @return ($description is null ? object : TestCall)
 */
function test(?string $description = null, ?Closure $closure = null): object
{
    if ($description === null) {
        return Running::test();
    }

    return Registry::current()->test($description, $closure);
}

function arch(string $description): ArchCall
{
    return new ArchCall(Registry::current()->test($description, null));
}

function describe(string $description, Closure $closure): void
{
    Registry::current()->describe($description, $closure);
}

function beforeEach(Closure $closure): void
{
    Registry::current()->hook('before', $closure);
}

function afterEach(Closure $closure): void
{
    Registry::current()->hook('after', $closure);
}

/** Runs once, before the file's first test, with no test case: what every test of the file shares. */
function beforeAll(Closure $closure): void
{
    Registry::current()->fileHook('first', $closure);
}

/** Runs once, after the file's last test, with no test case. */
function afterAll(Closure $closure): void
{
    Registry::current()->fileHook('last', $closure);
}

/**
 * The file's tests run while no other file runs: they share something, a database or a port, that no
 * other file may touch at the same time. In order, as every file's tests run.
 */
function alone(): void
{
    Registry::current()->alone = true;
}

/** @param class-string ...$classes a test case class, traits, or both */
function uses(string ...$classes): UsesCall
{
    return Registry::current()->uses($classes);
}

function pest(): UsesCall
{
    return Registry::current()->uses([]);
}

/** @param iterable<array-key, mixed>|Closure $rows */
function dataset(string $name, iterable|Closure $rows): void
{
    Registry::current()->dataset($name, $rows);
}

/** @param string $message what a failure says first */
function expect(mixed $value = null, string $message = ''): Expectation
{
    return new Expectation($value, message: $message);
}
