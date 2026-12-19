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

    /** A loose argument matcher, or one of the given alternatives. */
    public static function any(mixed ...$alternatives): Argument
    {
        return Argument::any(...$alternatives);
    }

    public static function anyOf(mixed ...$alternatives): Argument
    {
        return Argument::any(...$alternatives);
    }

    public static function notAnyOf(mixed ...$alternatives): Argument
    {
        return Argument::not(Argument::any(...$alternatives));
    }

    public static function on(Closure $matcher): Argument
    {
        return Argument::satisfies($matcher);
    }

    public static function satisfies(Closure $matcher): Argument
    {
        return Argument::satisfies($matcher);
    }

    public static function all(Closure $matcher): Argument
    {
        return Argument::all($matcher);
    }

    public static function type(string $type): Argument
    {
        return Argument::type($type);
    }

    public static function isType(string $type): Argument
    {
        return self::type($type);
    }

    public static function contains(mixed $value): Argument
    {
        return Argument::contains($value);
    }

    public static function same(mixed $value): Argument
    {
        return Argument::same($value);
    }

    public static function isSame(mixed $value): Argument
    {
        return Argument::same($value);
    }

    public static function not(mixed $value): Argument
    {
        return Argument::not($value);
    }

    public static function pattern(string $pattern): Argument
    {
        return Argument::pattern($pattern);
    }

    public static function matches(string $pattern): Argument
    {
        return Argument::pattern($pattern);
    }

    public static function capture(mixed &$reference): Argument
    {
        return Argument::capture($reference);
    }

    public static function remaining(): Argument
    {
        return Argument::remaining();
    }

    public static function none(): Argument
    {
        return Argument::none();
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
