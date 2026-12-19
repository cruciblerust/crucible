<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use Error;
use ReflectionFunction;
use ReflectionNamedType;
use Throwable;

/**
 * expect($value): a value and the matchers that judge it.
 *
 * Each matcher counts one assertion and throws AssertionFailed when it does
 * not hold, the expectation's message first. `->not` turns the next matcher
 * alone around. A name that is no matcher reaches the value itself: a method
 * of the value is called and a property or key is read, and the result is
 * expected in turn. `->each` asks the next matcher of every item (Each);
 * `->eventually()` asks it again until it holds (Eventually). A matcher a
 * file or scope adds (`expect()->extend()`) answers before the value's own
 * methods.
 *
 * @template-covariant TValue = mixed
 */
final class Expectation
{
    use MoreMatchers;

    /** @var array<string, Closure> the matchers files and scopes added, by name, for the process */
    private static array $added = [];

    public function __construct(
        public readonly mixed $value,
        private readonly bool $negated = false,
        private readonly string $message = '',
    ) {}

    public function __get(string $name): self|Each
    {
        if ($name === 'not') {
            return new self($this->value, !$this->negated, $this->message);
        }
        if ($name === 'each') {
            return $this->each();
        }
        if (is_array($this->value) && array_key_exists($name, $this->value)) {
            return new self($this->value[$name]);
        }
        if (is_object($this->value)) {
            return new self($this->value->{$name});
        }

        throw new Error("expect() has no `{$name}` to read on " . get_debug_type($this->value));
    }

    /** @param list<mixed> $arguments */
    public function __call(string $name, array $arguments): self
    {
        if (isset(self::$added[$name])) {
            if ($this->negated) {
                // A negated added matcher runs its positive form and passes
                // only when that fails (D-220, harvested from PHP Crucible v2).
                $positive = new self($this->value, false, $this->message);
                try {
                    Closure::bind(self::$added[$name], $positive, self::class)(...$arguments);
                } catch (AssertionFailed) {
                    return $this->again();
                }
                Assertions::$count++;
                throw new AssertionFailed(
                    ($this->message === '' ? '' : $this->message . "\n")
                    . 'Expected ' . Export::value($this->value) . " not to pass the added matcher `{$name}`.",
                );
            }
            Closure::bind(self::$added[$name], $this, self::class)(...$arguments);

            return $this->again();
        }
        // A method the value has, or one it answers through its own __call.
        if (is_object($this->value) && is_callable([$this->value, $name])) {
            return new self($this->value->{$name}(...$arguments));
        }

        throw new Error("crucible has no matcher `{$name}`");
    }

    public function and(mixed $value): self
    {
        return new self($value);
    }

    /**
     * Adds the matcher `$name`: `$matcher` runs with `$this` the expectation and the call's
     * arguments, and what it expects is the verdict. A name crucible's own matchers hold is
     * refused, since theirs would answer.
     */
    public function extend(string $name, Closure $matcher): void
    {
        if (method_exists(self::class, $name)) {
            throw new Error("expect() already has `{$name}`: an added matcher takes a name of its own");
        }
        self::$added[$name] = $matcher;
    }

    /**
     * With no closure, the next matcher asked of every item (Each). With one,
     * the closure is called with an expectation of each item and its key, and
     * the list is expected on.
     *
     * @param ?Closure(self, array-key): mixed $each
     */
    public function each(?Closure $each = null): self|Each
    {
        if (!is_iterable($this->value)) {
            throw new Error('expect()->each asks of the items of a list, and ' . get_debug_type($this->value) . ' has none');
        }
        if ($each === null) {
            return new Each($this->value, $this->message);
        }
        foreach ($this->value as $key => $item) {
            $each(new self($item, false, $this->message), $key);
        }

        return $this->again();
    }

    /**
     * The next matcher asked again, of what the closure answers anew, until it holds or
     * `$seconds` pass; between tries it sleeps until `$changes`, a file or folder, changes,
     * or on a clock of its own without one (Eventually).
     */
    public function eventually(float $seconds = 5.0, ?string $changes = null): Eventually
    {
        if (!$this->value instanceof Closure) {
            throw new Error('eventually asks a closure anew on each try, and this is ' . get_debug_type($this->value));
        }

        return new Eventually($this->value, $seconds, $changes, $this->message);
    }

    public function toBe(mixed $expected): self
    {
        return $this->holds($this->value === $expected, 'to be identical to ' . Export::value($expected));
    }

    public function toEqual(mixed $expected): self
    {
        return $this->holds($this->value == $expected, 'to equal ' . Export::value($expected));
    }

    public function toBeTrue(): self
    {
        return $this->holds($this->value === true, 'to be true');
    }

    public function toBeFalse(): self
    {
        return $this->holds($this->value === false, 'to be false');
    }

    public function toBeNull(): self
    {
        return $this->holds($this->value === null, 'to be null');
    }

    public function toBeEmpty(): self
    {
        return $this->holds(empty($this->value), 'to be empty');
    }

    public function toBeArray(): self
    {
        return $this->holds(is_array($this->value), 'to be an array');
    }

    public function toBeString(): self
    {
        return $this->holds(is_string($this->value), 'to be a string');
    }

    public function toBeInt(): self
    {
        return $this->holds(is_int($this->value), 'to be an int');
    }

    public function toBeFloat(): self
    {
        return $this->holds(is_float($this->value), 'to be a float');
    }

    public function toBeObject(): self
    {
        return $this->holds(is_object($this->value), 'to be an object');
    }

    public function toBeNumeric(): self
    {
        return $this->holds(is_numeric($this->value), 'to be numeric');
    }

    public function toBeDirectory(): self
    {
        return $this->holds(is_string($this->value) && is_dir($this->value), 'to be a directory');
    }

    /** The value is a string that decodes as JSON. */
    public function toBeJson(): self
    {
        $decodes = is_string($this->value) && json_validate($this->value);

        return $this->holds($decodes, 'to be JSON');
    }

    /**
     * Pest's `json()`: the value is a JSON string, and what it decodes to is
     * expected in turn, arrays for objects. It is a matcher, so it answers
     * before a `json()` of the value's own.
     */
    public function json(): self
    {
        $this->toBeJson();

        return new self(json_decode((string) $this->value, true), false, $this->message);
    }

    public function toBeInstanceOf(string $class): self
    {
        return $this->holds($this->value instanceof $class, "to be an instance of {$class}");
    }

    /** @param iterable<mixed> $haystack */
    public function toBeIn(iterable $haystack): self
    {
        $haystack = is_array($haystack) ? $haystack : iterator_to_array($haystack);

        return $this->holds(in_array($this->value, $haystack, true), 'to be one of ' . Export::value($haystack));
    }

    /**
     * A string contains each needle as a substring; anything iterable holds
     * each as an element, compared strictly. With `not`, none may be there.
     */
    public function toContain(mixed ...$needles): self
    {
        foreach ($needles as $needle) {
            if (is_string($this->value)) {
                if (!is_string($needle) && !is_int($needle) && !is_float($needle)) {
                    throw new AssertionFailed('toContain requires a string needle for a string value, got ' . get_debug_type($needle) . '.');
                }
                $this->holds(str_contains($this->value, (string) $needle), 'to contain ' . Export::value($needle));
            } elseif (is_array($this->value) || is_iterable($this->value)) {
                $items = is_array($this->value) ? $this->value : iterator_to_array($this->value);
                $this->holds(in_array($needle, $items, true), 'to contain ' . Export::value($needle));
            } else {
                throw new AssertionFailed('toContain expects a string, an array or an iterable, got ' . get_debug_type($this->value) . '.');
            }
        }

        return $this->again();
    }

    public function toStartWith(string $prefix): self
    {
        return $this->holds(is_string($this->value) && str_starts_with($this->value, $prefix), 'to start with ' . Export::value($prefix));
    }

    public function toEndWith(string $suffix): self
    {
        return $this->holds(is_string($this->value) && str_ends_with($this->value, $suffix), 'to end with ' . Export::value($suffix));
    }

    public function toMatch(string $pattern): self
    {
        return $this->holds(is_string($this->value) && preg_match($pattern, $this->value) === 1, "to match {$pattern}");
    }

    public function toHaveCount(int $count): self
    {
        $actual = is_countable($this->value) ? count($this->value) : null;

        return $this->holds($actual === $count, "to have {$count} items" . ($actual === null ? '' : ", it has {$actual}"));
    }

    /**
     * The key is there, read first as written and then as a dot path; with a
     * second argument, its value equals that.
     */
    public function toHaveKey(string|int $key, mixed ...$value): self
    {
        [$found, $actual] = $this->dig($key);
        $this->holds($found, 'to have the key ' . Export::value($key));
        if ($value !== [] && !$this->negated) {
            $this->holds($actual == $value[0], 'to have ' . Export::value($value[0]) . ' at ' . Export::value($key));
        }

        return $this->again();
    }

    /** Each key of `$expected` is there with an equal value. */
    public function toMatchArray(iterable $expected): self
    {
        $actual = is_array($this->value) ? $this->value : (is_iterable($this->value) ? iterator_to_array($this->value) : []);
        foreach ($expected as $key => $value) {
            $this->holds(array_key_exists($key, $actual) && $actual[$key] == $value, 'to have ' . Export::value($value) . ' at ' . Export::value($key));
        }

        return $this->again();
    }

    public function toBeGreaterThan(int|float $than): self
    {
        return $this->holds($this->value > $than, "to be greater than {$than}");
    }

    public function toBeGreaterThanOrEqual(int|float $than): self
    {
        return $this->holds($this->value >= $than, "to be at least {$than}");
    }

    public function toBeLessThan(int|float $than): self
    {
        return $this->holds($this->value < $than, "to be less than {$than}");
    }

    public function toBeLessThanOrEqual(int|float $than): self
    {
        return $this->holds($this->value <= $than, "to be at most {$than}");
    }

    public function toEqualWithDelta(int|float $expected, float $delta): self
    {
        return $this->holds(is_numeric($this->value) && abs($this->value - $expected) <= $delta, "to be within {$delta} of {$expected}");
    }

    /**
     * The value is a callable that throws. `$exception` is a class, a
     * closure whose first parameter's type is the class (it is called with
     * what was thrown), or else a part of the message. `$message` is a part
     * of the message.
     */
    public function toThrow(string|Closure $exception, ?string $exceptionMessage = null, ?string $message = null): self
    {
        $check = null;
        if ($exception instanceof Closure) {
            $check     = $exception;
            $type      = (new ReflectionFunction($exception))->getParameters()[0]?->getType();
            $exception = $type instanceof ReflectionNamedType ? $type->getName() : Throwable::class;
        }
        $isClass = class_exists($exception) || interface_exists($exception);
        $wanted  = $isClass ? $exception : Throwable::class;
        $part    = $isClass ? $exceptionMessage : $exception;

        if (!is_callable($this->value)) {
            $shown = $message ?? $this->message;
            throw new AssertionFailed(($shown === '' ? '' : $shown . "\n")
                . 'toThrow expects a callable, got ' . get_debug_type($this->value) . '.');
        }
        try {
            ($this->value)();
        } catch (AssertionFailed|Skipped $signal) {
            throw $signal;
        } catch (Throwable $thrown) {
            if (!$thrown instanceof $wanted) {
                return $this->holds(false, "to throw {$wanted}, it threw " . $thrown::class . ': ' . $thrown->getMessage(), $message);
            }
            if ($part !== null) {
                $this->holds(str_contains($thrown->getMessage(), $part), 'to throw a message containing ' . Export::value($part) . ', it said ' . Export::value($thrown->getMessage()), $message);
            } else {
                $this->holds(true, "to throw {$wanted}", $message);
            }
            if ($check !== null) {
                $check($thrown);
            }

            return $this->again();
        }

        return $this->holds(false, "to throw {$wanted}" . ($part === null ? '' : ' with ' . Export::value($part)), $message);
    }

    /**
     * The value fits a PHPStan type string (Shape). A failure names the first
     * place it stops fitting, not the whole value.
     */
    public function toMatchShape(string $type): self
    {
        $misfit = Shape::misfit($type, $this->value);
        if ($this->negated) {
            return $this->holds($misfit === null, "to match {$type}");
        }
        Assertions::$count++;
        if ($misfit !== null) {
            throw new AssertionFailed(
                ($this->message === '' ? '' : $this->message . "\n")
                . "Expected the value to match {$type}.\n{$misfit}",
            );
        }

        return $this->again();
    }

    /** @return array{bool, mixed} */
    private function dig(string|int $key): array
    {
        $value = $this->value;
        if (is_array($value) && array_key_exists($key, $value)) {
            return [true, $value[$key]];
        }
        foreach (explode('.', (string) $key) as $part) {
            if (is_array($value) && array_key_exists($part, $value)) {
                $value = $value[$part];
            } elseif (is_object($value) && property_exists($value, $part)) {
                $value = $value->{$part};
            } else {
                return [false, null];
            }
        }

        return [true, $value];
    }

    /** Counts the assertion and fails the test when it does not hold. */
    private function holds(bool $holds, string $what, ?string $message = null): self
    {
        Assertions::$count++;
        if ($holds === $this->negated) {
            $shown = $message ?? $this->message;
            throw new AssertionFailed(
                ($shown === '' ? '' : $shown . "\n")
                . 'Expected ' . Export::value($this->value) . ($this->negated ? ' not ' : ' ') . $what . '.',
            );
        }

        return $this->again();
    }

    /** The same value and message, `not` spent. */
    private function again(): self
    {
        return new self($this->value, false, $this->message);
    }
}
