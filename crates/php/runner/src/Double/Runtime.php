<?php

declare(strict_types=1);

namespace Crucible2\Runner\Double;

use LogicException;
use WeakMap;

/** Registry of a test's doubles, by object. */
final class Runtime
{
    /** @var ?WeakMap<object, DoubleState> */
    private static ?WeakMap $states = null;

    /** @var ?WeakMap<object, InvocationCount> */
    private static ?WeakMap $pending = null;

    public static function register(object $object, DoubleState $state): void
    {
        self::$states ??= new WeakMap();
        self::$states[$object] = $state;
    }

    public static function state(object $object): DoubleState
    {
        if (self::$states === null || !isset(self::$states[$object])) {
            throw new LogicException('this object is not a Crucible double');
        }

        return self::$states[$object];
    }

    public static function pending(object $object, InvocationCount $count): void
    {
        self::$pending ??= new WeakMap();
        self::$pending[$object] = $count;
    }

    public static function takePending(object $object): ?InvocationCount
    {
        if (self::$pending === null || !isset(self::$pending[$object])) {
            return null;
        }
        $count = self::$pending[$object];
        unset(self::$pending[$object]);

        return $count;
    }

    public static function call(object $object, string $method, array $args): mixed
    {
        return self::state($object)->invoke($method, $args);
    }
}
