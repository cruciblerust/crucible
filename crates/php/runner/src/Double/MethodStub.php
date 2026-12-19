<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use Closure;
use Crucible2\Runner\Export;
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

    /** @var ?list<mixed>|array<int|string, mixed> */
    public ?array $expectedArgs = null;

    /** @var list<array{kind: string, value: mixed}> */
    public array $returns = [];

    /** @var list<list<mixed>> arguments every call received */
    public array $calls = [];

    private int $returnIndex = 0;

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

    public function atLeast(int $count = 1): self
    {
        return $this->expects(InvocationCount::atLeast($count));
    }

    public function atMost(int $count): self
    {
        return $this->expects(InvocationCount::atMost($count));
    }

    public function byDefault(): self
    {
        return $this;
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
        $this->returnIndex = 0;

        return $this;
    }

    public function andReturn(mixed ...$values): self
    {
        return $this->willReturn(...$values);
    }

    public function andReturns(array $values): self
    {
        return $this->willReturn(...$values);
    }

    public function andReturnValues(array $values): self
    {
        return $this->willReturn(...$values);
    }

    public function andReturnNull(): self
    {
        return $this->willReturn(null);
    }

    public function andReturnTrue(): self
    {
        return $this->willReturn(true);
    }

    public function andReturnFalse(): self
    {
        return $this->willReturn(false);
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
        $this->returnIndex = 0;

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
        $this->returnIndex = 0;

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

    public function hasReturn(): bool
    {
        return $this->returns !== [];
    }

    /**
     * The return for the next call: sequential values/throwing hold the last
     * entry once the queue runs out (harvested from jasonmccreary/double).
     *
     * @param list<mixed> $args
     */
    public function nextReturn(array $args): mixed
    {
        if ($this->returns === []) {
            return null;
        }
        $index = min($this->returnIndex, count($this->returns) - 1);
        $this->returnIndex++;
        $action = $this->returns[$index];

        return match ($action['kind']) {
            'return'   => $action['value'],
            'callback' => $action['value'](...$args),
            'throw'    => throw $action['value'],
            default    => null,
        };
    }

    /** @return list<array{kind: string, value: mixed}> */
    public function takeReturns(): array
    {
        $all = $this->returns;
        $this->returns = [];
        $this->returnIndex = 0;

        return $all;
    }

    /** Whether this expectation pins down at least one argument beyond any(). */
    public function isSpecific(): bool
    {
        if ($this->expectedArgs === null) {
            return false;
        }
        if ($this->expectedArgs === []) {
            return true;
        }
        foreach ($this->expectedArgs as $expected) {
            if ($expected instanceof Argument && $expected->kind === 'any') {
                continue;
            }

            return true;
        }

        return false;
    }

    public function argsMatch(array $args): bool
    {
        if ($this->expectedArgs === null) {
            return true;
        }
        $expectedArgs = $this->expectedArgs;
        if (count($expectedArgs) === 1 && array_is_list($expectedArgs)) {
            $single = $expectedArgs[0];
            if ($single instanceof Closure) {
                return (bool) $single(...$args);
            }
            if ($single instanceof Argument) {
                if ($single->kind === 'all') {
                    return $single->matches($args);
                }
                if ($single->kind === 'none') {
                    return $args === [];
                }
            }
        }

        $trailing = false;
        $last     = null;
        if ($expectedArgs !== [] && !array_is_list($expectedArgs)) {
            $last = end($expectedArgs);
        } elseif ($expectedArgs !== []) {
            $last = $expectedArgs[array_key_last($expectedArgs)];
        }
        if ($last instanceof Argument && $last->kind === 'remaining') {
            $trailing = true;
            array_pop($expectedArgs);
        }

        if ($trailing ? count($args) < count($expectedArgs) : count($args) !== count($expectedArgs)) {
            return false;
        }
        foreach ($expectedArgs as $index => $expected) {
            if (!array_key_exists($index, $args)) {
                return false;
            }
            $actual = $args[$index];
            if ($expected instanceof Argument) {
                if (!$expected->matches($actual)) {
                    return false;
                }
            } elseif ($expected instanceof Closure) {
                if (!$expected($actual)) {
                    return false;
                }
            } elseif ($actual != $expected) {
                return false;
            }
        }

        return true;
    }

    /** Capture values for any Argument::capture() constraints once the match is chosen. */
    public function captureArguments(array $args): void
    {
        foreach ($this->expectedArgs ?? [] as $index => $expected) {
            if ($expected instanceof Argument && $expected->kind === 'capture') {
                $expected->applyCapture($args[$index] ?? null);
            }
        }
    }

    public function verify(): void
    {
        if (!$this->hasExpectation || $this->count === null) {
            return;
        }
        $matched = array_filter($this->calls, fn (array $args): bool => $this->argsMatch($args));
        if (!$this->count->matches(count($matched))) {
            $message = "Expected {$this->method}() to be called {$this->count->describe()}, it was called " . count($calls = $this->calls) . ' time' . (count($calls) === 1 ? '' : 's') . '.';
            if ($calls !== []) {
                $message .= "\nCalls received:";
                foreach ($calls as $args) {
                    $message .= "\n  {$this->method}(" . implode(', ', array_map([Export::class, 'value'], $args)) . ')';
                }
            }
            if ($this->expectedArgs !== null && count($matched) === 0) {
                $message .= "\nExpected arguments: " . implode(', ', array_map(
                    static fn (mixed $expected): string => $expected instanceof Argument ? $expected->describe() : ($expected instanceof Closure ? 'closure' : Export::value($expected)),
                    $this->expectedArgs,
                ));
            }
            throw new \Crucible2\Runner\PhpUnit\ExpectationFailedException($message);
        }
    }
}
