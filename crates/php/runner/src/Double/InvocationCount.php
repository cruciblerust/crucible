<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

/** How many times a mock method is expected to be called. */
final class InvocationCount
{
    private function __construct(private readonly string $kind, private readonly ?int $count = null) {}

    public static function any(): self
    {
        return new self('any');
    }

    public static function never(): self
    {
        return new self('exact', 0);
    }

    public static function once(): self
    {
        return new self('exact', 1);
    }

    public static function exactly(int $count): self
    {
        return new self('exact', max(0, $count));
    }

    public static function atLeastOnce(): self
    {
        return new self('atLeast', 1);
    }

    public static function atLeast(int $count): self
    {
        return new self('atLeast', max(0, $count));
    }

    public static function atMost(int $count): self
    {
        return new self('atMost', max(0, $count));
    }

    public function matches(int $actual): bool
    {
        return match ($this->kind) {
            'any'    => true,
            'exact'  => $actual === $this->count,
            'atLeast' => $actual >= $this->count,
            'atMost' => $actual <= $this->count,
            default  => false,
        };
    }

    public function describe(): string
    {
        return match ($this->kind) {
            'any'    => 'any number of times',
            'exact'  => $this->count === 1 ? 'once' : ($this->count === 0 ? 'never' : "exactly {$this->count} times"),
            'atLeast' => "at least {$this->count} times",
            'atMost' => "at most {$this->count} times",
            default  => 'a number of times',
        };
    }
}
