<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use LogicException;

/**
 * What one file declares while it is read: its tests, hooks, uses() calls
 * and named datasets. The test API's global functions write here; the
 * runner reads it once the file has loaded.
 */
final class Registry
{
    private static ?self $current = null;

    /** @var list<TestCall> */
    public array $tests = [];

    /** @var list<array{when: 'before'|'after', describe: list<string>, body: Closure}> */
    public array $hooks = [];

    /** @var array{first: list<Closure>, last: list<Closure>} the file's own hooks, once before its first test and once after its last */
    public array $fileHooks = ['first' => [], 'last' => []];

    /** @var list<UsesCall> */
    public array $uses = [];

    /** Whether the file's tests run while no other file runs. */
    public bool $alone = false;

    /** @var array<string, iterable<array-key, mixed>|Closure> */
    public array $datasets = [];

    /** @var list<string> the describe() blocks being read, outermost first */
    private array $describe = [];

    public static function current(): self
    {
        return self::$current ?? throw new LogicException('the test API is called outside a file crucible is reading');
    }

    /** Reads `$load` with this registry current, and returns to the previous one after. */
    public function reading(Closure $load): void
    {
        $previous      = self::$current;
        self::$current = $this;
        try {
            $load();
        } finally {
            self::$current = $previous;
        }
    }

    public function test(string $name, ?Closure $body): TestCall
    {
        $call = new TestCall($name, $body, $this->describe);
        // The file's code runs through eval(), whose lines are the Markdown's: the innermost
        // such frame is the line the test is declared on.
        foreach (debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS) as $frame) {
            if (str_contains($frame['file'] ?? '', "eval()'d code")) {
                $call->line = $frame['line'] ?? null;
                break;
            }
        }

        return $this->tests[] = $call;
    }

    public function describe(string $name, Closure $body): void
    {
        $this->describe[] = $name;
        try {
            $body();
        } finally {
            array_pop($this->describe);
        }
    }

    /** @param 'before'|'after' $when */
    public function hook(string $when, Closure $body): void
    {
        $this->hooks[] = ['when' => $when, 'describe' => $this->describe, 'body' => $body];
    }

    /**
     * A hook for the whole file, so it belongs to no describe() block.
     *
     * @param 'first'|'last' $when
     */
    public function fileHook(string $when, Closure $body): void
    {
        if ($this->describe !== []) {
            throw new LogicException('a file hook runs once for the whole file, so it is declared outside describe()');
        }
        $this->fileHooks[$when][] = $body;
    }

    /** @param list<string> $classes */
    public function uses(array $classes): UsesCall
    {
        return $this->uses[] = new UsesCall(array_values($classes));
    }

    /** @param iterable<array-key, mixed>|Closure $rows */
    public function dataset(string $name, iterable|Closure $rows): void
    {
        $this->datasets[$name] = $rows;
    }
}
