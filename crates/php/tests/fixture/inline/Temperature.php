<?php

declare(strict_types=1);

namespace Fixture\Inline;

use InvalidArgumentException;
use LucianoPereira\Crucible\Attributes\Check;

/**
 * Tests written inside the source, in Crucible's inline dialect. The attribute's class is
 * nowhere: crucible reads its arguments and never builds it.
 *
 * @crucible expect(Temperature::fahrenheit(100.0))->toBe(212.0)
 */
final class Temperature
{
    public function __construct(private readonly float $unit = 1.0) {}

    /**
     * @crucible expect(Temperature::fahrenheit(-40.0))->toBe(-40.0)
     * @crucible expect(Temperature::fahrenheit(0.0))->toBe(33.0)
     */
    #[Check(args: [0.0], returns: 32.0, name: 'freezing')]
    #[Check([37], 98.6)]
    #[Check(args: [0.0], returns: 33.0, name: 'a wrong claim')]
    public static function fahrenheit(float $celsius): float
    {
        return self::round($celsius * 9 / 5 + 32);
    }

    #[Check(args: [-300.0], throws: InvalidArgumentException::class, name: 'below absolute zero')]
    #[Check(args: [-300.0], throws: \RangeException::class, name: 'the wrong exception')]
    #[Check(args: [0.0], throws: InvalidArgumentException::class, name: 'nothing thrown')]
    #[Check(args: [20.0], name: 'it runs')]
    public static function kelvin(float $celsius): float
    {
        if ($celsius < -273.15) {
            throw new InvalidArgumentException('below absolute zero');
        }

        return $celsius + 273.15;
    }

    #[Check(args: [1.04], returns: 1.0, name: 'a private helper')]
    private static function round(float $value): float
    {
        return round($value, 1);
    }

    #[Check(args: [3.0], returns: 3.0, name: 'an instance each')]
    #[Check(args: ['degrees' => 2.0], returns: 2.0, name: 'by name')]
    public function scale(float $degrees): float
    {
        return $degrees * $this->unit;
    }

    #[Check(args: [], name: 'check 1')]
    public static function broken(): never
    {
        throw new \RuntimeException('it breaks');
    }
}

/**
 * The closer may end the tag's line. (A docblock all on one line is no doctest: the tag
 * starts its line, as in Crucible.)
 *
 * @crucible expect(celsius(212.0))->toBe(100.0) */
#[Check(args: [32.0], returns: 0.0)]
function celsius(float $fahrenheit): float
{
    return ($fahrenheit - 32) * 5 / 9;
}
