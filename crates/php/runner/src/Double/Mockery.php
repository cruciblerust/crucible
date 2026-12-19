<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use Closure;
use Crucible2\Runner\Assertions;

/**
 * A small Mockery-compatible facade over the same generated doubles:
 * `Mockery::mock(Foo::class)->shouldReceive('bar')->once()->with(1)->andReturn(2)`.
 * It is aliased to global `Mockery` only when the run declares `mockery`.
 */
final class Mockery
{
    private static ?Factory $factory = null;

    private static function factory(): Factory
    {
        return self::$factory ??= new Factory();
    }

    /** @param class-string|list<class-string> $abstract */
    public static function mock(string|array $abstract): object
    {
        return self::factory()->create($abstract);
    }

    /** A spy over a class or an existing object (the object's public state is copied). */
    public static function spy(object|string $subject): object
    {
        $class = is_object($subject) ? $subject::class : $subject;
        $mock = self::factory()->create($class);
        if (is_object($subject)) {
            foreach (get_object_vars($subject) as $key => $value) {
                $mock->{$key} = $value;
            }
        }

        return $mock;
    }

    /** A loose argument matcher. */
    public static function any(): Closure
    {
        return static fn (): bool => true;
    }

    public static function on(Closure $matcher): Closure
    {
        return $matcher;
    }

    public static function type(string $type): Closure
    {
        return static fn (mixed $value): bool => $value instanceof $type;
    }

    public static function isType(string $type): Closure
    {
        return self::type($type);
    }

    public static function contains(mixed $value): Closure
    {
        return static fn (mixed $actual): bool => is_array($actual) ? in_array($value, $actual, true) : str_contains((string) $actual, (string) $value);
    }

    public static function resetContainer(): void
    {
        self::$factory = null;
    }

    /** Verifies outstanding Mockery expectations; called by TestCase after tearDown. */
    public static function close(): void
    {
        $factory = self::$factory;
        $count   = $factory?->expectationCount() ?? 0;
        self::$factory = null;
        $factory?->verify();
        if ($count > 0) {
            Assertions::$count += $count;
        }
    }
}
