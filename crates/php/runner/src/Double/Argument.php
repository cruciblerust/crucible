<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use Closure;
use Crucible2\Runner\Export;
use InvalidArgumentException;
use Stringable;

/**
 * Argument matchers for a double's with()/withArgs(), harvested from
 * jasonmccreary/double: any(), type(), same(), matches(), contains(),
 * capture(), satisfies(), all(), remaining(), none() and not().
 */
final class Argument
{
    /**
     * @param Closure(mixed): bool       $matches
     * @param ?Closure(mixed): void      $capture
     */
    private function __construct(
        private readonly Closure $matches,
        private readonly string $description,
        private readonly ?Closure $capture = null,
        public readonly string $kind = 'value',
    ) {}

    public function matches(mixed $actual): bool
    {
        return (bool) ($this->matches)($actual);
    }

    public function applyCapture(mixed $actual): void
    {
        if ($this->capture !== null) {
            ($this->capture)($actual);
        }
    }

    public function describe(): string
    {
        return $this->description;
    }

    public static function any(mixed ...$alternatives): self
    {
        if ($alternatives === []) {
            return new self(static fn (mixed $actual): bool => true, 'any()', kind: 'any');
        }
        $matchers = array_map(static fn (mixed $alternative): self => $alternative instanceof self
            ? $alternative
            : new self(static fn (mixed $actual): bool => $actual == $alternative, Export::value($alternative)), $alternatives);

        return new self(
            static function (mixed $actual) use ($matchers): bool {
                foreach ($matchers as $matcher) {
                    if ($matcher->matches($actual)) {
                        return true;
                    }
                }

                return false;
            },
            'any(' . implode(', ', array_map(static fn (self $matcher): string => $matcher->describe(), $matchers)) . ')',
        );
    }

    public static function type(string $type): self
    {
        $lower = strtolower($type);
        $check = match ($lower) {
            'int', 'integer' => static fn (mixed $actual): bool => is_int($actual),
            'float', 'double'  => static fn (mixed $actual): bool => is_float($actual),
            'string' => static fn (mixed $actual): bool => is_string($actual),
            'bool', 'boolean' => static fn (mixed $actual): bool => is_bool($actual),
            'array' => static fn (mixed $actual): bool => is_array($actual),
            'object' => static fn (mixed $actual): bool => is_object($actual),
            'callable' => static fn (mixed $actual): bool => is_callable($actual),
            'iterable' => static fn (mixed $actual): bool => is_iterable($actual),
            'null' => static fn (mixed $actual): bool => $actual === null,
            'resource' => static fn (mixed $actual): bool => is_resource($actual),
            'numeric' => static fn (mixed $actual): bool => is_numeric($actual),
            'scalar' => static fn (mixed $actual): bool => is_scalar($actual),
            'mixed' => static fn (mixed $actual): bool => true,
            default => static fn (mixed $actual): bool => $actual instanceof $type,
        };

        return new self($check, "type({$type})");
    }

    public static function same(mixed $expected): self
    {
        return new self(static fn (mixed $actual): bool => $actual === $expected, 'same(' . Export::value($expected) . ')');
    }

    public static function pattern(string $pattern): self
    {
        if (@preg_match($pattern, '') === false) {
            throw new InvalidArgumentException("`{$pattern}` is not a valid regular expression.");
        }

        return new self(
            static fn (mixed $actual): bool => (is_string($actual) || $actual instanceof Stringable)
                && preg_match($pattern, (string) $actual) === 1,
            'matches(' . Export::value($pattern) . ')',
        );
    }

    public static function contains(mixed $needle): self
    {
        return new self(
            static function (mixed $actual) use ($needle): bool {
                if (!is_iterable($actual)) {
                    return false;
                }
                foreach ($actual as $key => $value) {
                    if ($needle instanceof self) {
                        if ($needle->matches($value)) {
                            return true;
                        }
                    } elseif ($needle instanceof Closure) {
                        if ($needle($value, $key)) {
                            return true;
                        }
                    } elseif ($value == $needle) {
                        return true;
                    }
                }

                return false;
            },
            'contains(' . ($needle instanceof self ? $needle->describe() : Export::value($needle)) . ')',
        );
    }

    public static function capture(mixed &$reference): self
    {
        $capture = static function (mixed $actual) use (&$reference): void {
            $reference = $actual;
        };

        return new self(static fn (mixed $actual): bool => true, 'capture()', $capture, 'capture');
    }

    public static function satisfies(Closure $predicate): self
    {
        return new self(static fn (mixed $actual): bool => (bool) $predicate($actual), 'satisfies(...)');
    }

    public static function all(Closure $predicate): self
    {
        return new self(static fn (mixed $arguments): bool => is_array($arguments) && (bool) $predicate(...$arguments), 'all(...)', kind: 'all');
    }

    public static function remaining(): self
    {
        return new self(static fn (mixed $actual): bool => true, 'remaining()', kind: 'remaining');
    }

    public static function none(): self
    {
        return new self(static fn (mixed $actual): bool => true, 'none()', kind: 'none');
    }

    public static function not(mixed $expected): self
    {
        if ($expected instanceof self) {
            return new self(static fn (mixed $actual): bool => !$expected->matches($actual), 'not(' . $expected->describe() . ')');
        }

        return new self(static fn (mixed $actual): bool => $actual != $expected, 'not(' . Export::value($expected) . ')');
    }
}
