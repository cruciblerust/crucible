<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Error;

/**
 * `expect($items)->each`: the next matcher asked of every item, in order, each
 * an expectation of its own with the list's message, so the first item that
 * does not hold fails the test and names itself. `not` turns the next matcher
 * alone around for every item; `and()` goes back to expecting one value.
 */
final class Each
{
    /** @param iterable<mixed> $items */
    public function __construct(
        private readonly iterable $items,
        private readonly string $message,
        private readonly bool $negated = false,
    ) {}

    public function __get(string $name): self
    {
        if ($name === 'not') {
            return new self($this->items, $this->message, !$this->negated);
        }

        throw new Error("expect()->each has no `{$name}` to read: it asks the next matcher of every item");
    }

    /** @param list<mixed> $arguments */
    public function __call(string $name, array $arguments): self
    {
        foreach ($this->items as $item) {
            $expectation = new Expectation($item, $this->negated, $this->message);
            $expectation->{$name}(...$arguments);
        }

        return new self($this->items, $this->message);
    }

    public function and(mixed $value): Expectation
    {
        return new Expectation($value);
    }
}
