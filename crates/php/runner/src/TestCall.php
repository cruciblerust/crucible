<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;

/**
 * One it() or test() as the file declared it: its name, its body and what
 * the chain after it added.
 */
final class TestCall
{
    /** @var list<iterable<array-key, mixed>|Closure|string> one entry per ->with() */
    public array $datasets = [];

    /** @var array{0: string, 1: ?string}|null the exception class and message part ->throws() expects */
    public ?array $throws = null;

    /** Why the test is skipped, or null when it runs. */
    public ?string $skip = null;

    /** @var list<string> */
    public array $groups = [];

    /** @var list<string> the tests above it that must pass first, by name, as ->depends() gave them */
    public array $depends = [];

    /** The line of the file the test is declared on, which places it under its heading. */
    public ?int $line = null;

    /**
     * @param list<string> $describe the describe() blocks around it, outermost first
     */
    public function __construct(
        public readonly string $name,
        public ?Closure $body,
        public readonly array $describe,
    ) {}

    /** @param iterable<array-key, mixed>|Closure|string $data */
    public function with(iterable|Closure|string $data): self
    {
        $this->datasets[] = $data;

        return $this;
    }

    /** @param class-string $exception */
    public function throws(string $exception, ?string $message = null): self
    {
        $this->throws = [$exception, $message];

        return $this;
    }

    public function skip(bool|string|Closure $condition = true, string $message = ''): self
    {
        if (is_string($condition)) {
            [$condition, $message] = [true, $condition];
        }
        if ($condition instanceof Closure) {
            $condition = (bool) $condition();
        }
        if ($condition) {
            $this->skip = $message;
        }

        return $this;
    }

    /**
     * Pest's way to order tests, read as Pest means it: runs after the named tests above it,
     * each named as its id reads inside its describe() block or the file (`it ...` for an
     * it()), and gets what each returned after its own dataset row. When one did not pass,
     * this test is skipped. Crucible's own way is a `Step` heading (Markdown::steps).
     */
    public function depends(string ...$names): self
    {
        array_push($this->depends, ...$names);

        return $this;
    }

    public function group(string ...$groups): self
    {
        array_push($this->groups, ...$groups);

        return $this;
    }

    /** The test's id inside its file: describe blocks, then its name. */
    public function id(): string
    {
        return implode(' > ', [...$this->describe, $this->name]);
    }
}
