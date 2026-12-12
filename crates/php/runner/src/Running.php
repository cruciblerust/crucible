<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use LogicException;

/**
 * The test case of the test running now, what `test()` with no description answers: a helper outside the test's
 * closure reaches the test through it, `test()->post(...)`. The runner sets it before setUp and clears it after
 * tearDown, so outside a test there is none.
 */
final class Running
{
    public static ?object $test = null;

    public static function test(): object
    {
        return self::$test ?? throw new LogicException('test() with no description is the running test, and no test is running');
    }
}
