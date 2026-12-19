<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use Closure;
use Throwable;

/**
 * Configures one method of a mock or stub: the spelling after
 * `expects($this->once())->method('charge')` or `method('charge')`.
 */
final class MethodStub
{
    public bool $hasExpectation = false;

    /** @var ?InvocationCount */
    public ?InvocationCount $count = null;

    /** @var ?list<mixed> */
    public ?array $expectedArgs = null;

    /** @var list<array{kind: string, value: mixed}> */
    public array $returns = [];

    /** @var list<list<mixed>> arguments every call received */
    public array $calls = [];

    public function __construct(public readonly DoubleState $state, public readonly string $method) {}

    public function expects(InvocationCount $count): self
    {
        $this->hasExpectation = true;
        $this->count = $count;

        return $this;
    }

    public function once(): self
    {
        return $this->expects(InvocationCount::once());
    }

    public function twice(): self
    {
        return $this->expects(InvocationCount::exactly(2));
    }

    public function never(): self
    {
        return $this->expects(InvocationCount::never());
    }

    public function zeroOrMoreTimes(): self
    {
        return $this->expects(InvocationCount::any());
    }

    public function times(int $count): self
    {
        return $this->expects(InvocationCount::exactly($count));
    }

    public function atLeast(): self
    {
        return $this->expects(InvocationCount::atLeastOnce());
    }

    /** @param mixed ...$args */
    public function with(mixed ...$args): self
    {
        $this->expectedArgs = $args;

        return $this;
    }

    public function withAnyArgs(): self
    {
        $this->expectedArgs = null;

        return $this;
    }

    public function withArgs(Closure $matcher): self
    {
        $this->expectedArgs = [$matcher];

        return $this;
    }

    public function willReturn(mixed ...$values): self
    {
        foreach ($values as $value) {
            $this->returns[] = ['kind' => 'return', 'value' => $value];
        }

        return $this;
    }

    public function andReturn(mixed ...$values): self
    {
        return $this->willReturn(...$values);
    }

    public function andReturns(array $values): self
    {
        foreach ($values as $value) {
            $this->willReturn($value);
        }

        return $this;
    }

    public function andReturnSelf(): self
    {
        return $this->willReturnSelf();
    }

    public function willReturnSelf(): self
    {
        return $this->willReturn($this->state->object);
    }

    public function willReturnCallback(Closure $callback): self
    {
        $this->returns[] = ['kind' => 'callback', 'value' => $callback];

        return $this;
    }

    public function andReturnUsing(Closure $callback): self
    {
        return $this->willReturnCallback($callback);
    }

    public function willReturnMap(array $map): self
    {
        return $this->willReturnCallback(static function (mixed ...$args) use ($map): mixed {
            foreach ($map as $row) {
                $expected = array_slice($row, 0, -1);
                if ($expected == $args) {
                    return $row[array_key_last($row)];
                }
            }

            return null;
        });
    }

    public function willThrowException(Throwable $exception): self
    {
        $this->returns[] = ['kind' => 'throw', 'value' => $exception];

        return $this;
    }

    public function andThrow(Throwable|string $exception): self
    {
        if (is_string($exception)) {
            $exception = new \RuntimeException($exception);
        }

        return $this->willThrowException($exception);
    }

    public function andThrowExceptions(array $exceptions): self
    {
        foreach ($exceptions as $exception) {
            $this->andThrow($exception);
        }

        return $this;
    }

    /** @return list<array{kind: string, value: mixed}> */
    public function takeReturns(): array
    {
        $all = $this->returns;
        $this->returns = [];

        return $all;
    }

    public function argsMatch(array $args): bool
    {
        if ($this->expectedArgs === null) {
            return true;
        }
        if (count($this->expectedArgs) === 1 && $this->expectedArgs[0] instanceof Closure) {
            $matcher = $this->expectedArgs[0];

            return (bool) $matcher(...$args);
        }
        if (count($args) !== count($this->expectedArgs)) {
            return false;
        }
        foreach ($this->expectedArgs as $i => $expected) {
            if ($expected instanceof Closure) {
                if (!$expected($args[$i])) {
                    return false;
                }
            } elseif ($args[$i] != $expected) {
                return false;
            }
        }

        return true;
    }

    public function verify(): void
    {
        if (!$this->hasExpectation || $this->count === null) {
            return;
        }
        $matched = array_filter($this->calls, fn (array $args): bool => $this->argsMatch($args));
        if (!$this->count->matches(count($matched))) {
            throw new \Crucible2\Runner\PhpUnit\ExpectationFailedException(
                "Expected {$this->method}() to be called {$this->count->describe()}, it was called " . count($calls = $this->calls) . ' time' . (count($calls) === 1 ? '' : 's') . '.',
            );
        }
    }
}
