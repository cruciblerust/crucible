<?php

declare(strict_types=1);

// The test API a .crucible.md file calls, in the global namespace where the
// file's code expects it. Each function hands its call to the file being read.

use Crucible2\Runner\ArchCall;
use Crucible2\Runner\Gen;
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

/**
 * Compute a value once per run across parallel workers and reuse it: the
 * first worker runs the closure while others wait and read the cached value.
 * Serializable values only (arrays, scalars, plain objects).
 *
 * @param Closure(): mixed $compute
 */
function memo(string $key, Closure $compute): mixed
{
    return \Crucible2\Runner\Memo::remember($key, $compute);
}

/**
 * A fixture declared in frontmatter `crucible.fixtures` (a callable `call`, a
 * `command`, or a static `value`), computed once per run across workers.
 */
function fixture(string $name): mixed
{
    $fixtures = \Crucible2\Runner\Context::get('fixtures');
    if (!is_array($fixtures) || !array_key_exists($name, $fixtures)) {
        throw new Error("fixture `{$name}` is not declared in frontmatter");
    }
    $spec = $fixtures[$name];
    if (is_array($spec) && array_is_list($spec)) {
        $spec = ['call' => $spec];
    }
    if (!is_array($spec)) {
        $spec = ['value' => $spec];
    }

    return \Crucible2\Runner\Memo::remember('fixture:' . $name, static function () use ($spec, $name): mixed {
        if (array_key_exists('value', $spec)) {
            return $spec['value'];
        }
        if (isset($spec['call'])) {
            $call = $spec['call'];
            if (!is_array($call) || !is_callable($call)) {
                throw new Error("fixture `{$name}` call is not callable");
            }

            return $call();
        }
        if (isset($spec['command'])) {
            $argv = is_array($spec['command']) ? array_values($spec['command']) : [$spec['command']];
            if ($argv === [] || !is_string($argv[0]) || $argv[0] === '') {
                throw new Error("fixture `{$name}` command is empty");
            }
            $process = proc_open($argv, [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
            if (!is_resource($process)) {
                throw new RuntimeException("fixture `{$name}` command did not start");
            }
            $out = stream_get_contents($pipes[1]);
            $err = stream_get_contents($pipes[2]);
            fclose($pipes[1]);
            fclose($pipes[2]);
            $code = proc_close($process);
            if ($code !== 0) {
                throw new RuntimeException("fixture `{$name}` command exited {$code}: " . trim((string) $err));
            }
            $out = (string) $out;
            if (($spec['json'] ?? false) === true) {
                $decoded = json_decode($out, true, flags: JSON_THROW_ON_ERROR);
                if (!is_array($decoded) && !is_scalar($decoded) && $decoded !== null) {
                    throw new RuntimeException("fixture `{$name}` JSON is not a value");
                }

                return $decoded;
            }

            return rtrim($out, "\r\n");
        }
        throw new Error("fixture `{$name}` declares neither call, command nor value");
    });
}

/**
 * Read a frontmatter value from the test's merged context, or all of it with
 * no key. Dotted keys read nested maps: `meta('refs.ticket')`.
 */
function meta(?string $key = null, mixed $default = null): mixed
{
    return \Crucible2\Runner\Context::get($key, $default);
}

/** @param string $message what a failure says first */
function expect(mixed $value = null, string $message = ''): Expectation
{
    return new Expectation($value, message: $message);
}

/**
 * A property test: draw each generator (or callable) argument a number of
 * times and run the last closure with them. A failure names the drawn values.
 */
function property(string $description, mixed ...$arguments): TestCall
{
    $call = Registry::current()->test($description, null);
    $call->body = function () use ($arguments): mixed {
        $fn = array_pop($arguments);
        if (!$fn instanceof Closure) {
            throw new Error('property() takes generators and a final closure');
        }
        for ($round = 0; $round < 25; $round++) {
            $values = [];
            foreach ($arguments as $gen) {
                $values[] = $gen instanceof Gen ? $gen->draw() : ($gen instanceof Closure ? $gen() : $gen);
            }
            try {
                Closure::bind($fn, $this, $this::class)(...$values);
            } catch (\Throwable $e) {
                throw new \Crucible2\Runner\AssertionFailed(
                    "Property failed on round " . ($round + 1) . " with " . \Crucible2\Runner\Export::value($values) . ": " . $e->getMessage(),
                );
            }
        }
        return null;
    };

    return $call;
}

/** Run `$subject` once for each row of `$rows` as separate tests. */
function table(callable $subject, iterable $rows): void
{
    $index = 0;
    foreach ($rows as $key => $row) {
        $args = is_array($row) ? $row : [$row];
        $name = is_int($key) ? (string) $index : (string) $key;
        Registry::current()->test($name, static fn (): mixed => $subject(...$args));
        $index++;
    }
}

if (!class_exists('Gen', false)) {
    class_alias(\Crucible2\Runner\Gen::class, 'Gen');
}

/** Thrown inside a Kaly-style `check($description, $callback)` to report a failure. */
class CheckFailure extends \RuntimeException {}

/**
 * A standalone assertion: either `check(bool $condition, string $message = '')`
 * or Kaly Tests' `check(string $description, Closure $callback)`, where the
 * callback throws CheckFailure when the check does not hold.
 */
function check(mixed $condition, mixed $detail = ''): void
{
    if (is_string($condition) && $detail instanceof Closure) {
        \Crucible2\Runner\Assertions::$count++;
        try {
            $detail();
        } catch (CheckFailure $failure) {
            throw new \Crucible2\Runner\AssertionFailed($condition . ($failure->getMessage() === '' ? '' : ': ' . $failure->getMessage()));
        }
        return;
    }
    if (!is_bool($condition)) {
        throw new \Crucible2\Runner\AssertionFailed('check expects a boolean condition or a description and a closure.');
    }
    if (!$condition) {
        throw new \Crucible2\Runner\AssertionFailed(is_string($detail) && $detail !== '' ? $detail : 'The check did not hold.');
    }
    \Crucible2\Runner\Assertions::$count++;
}
