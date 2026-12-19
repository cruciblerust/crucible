<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

use LogicException;
use Throwable;

/**
 * The foreign names crucible answers, by the declaration that claims them.
 * A declaration is the run's to make, never inferred from what the project
 * installs: undeclared, no name is aliased, and a miss on one says so. The
 * names are for code the project cannot edit, such as Laravel's TestCase,
 * which extends PHPUnit's. They load before the project's bootstrap, all of a
 * declaration at once, so a `catch` or `instanceof` that never autoloads
 * still sees them; a name something already declared refuses the run before
 * any is aliased, so no process answers half of them.
 */
final class Names
{
    /**
     * The PHPUnit names Laravel, Hallmark and Laravents call, and the two of
     * PHPUnit's own packages Laravel's ArraySubset builds on a failure.
     *
     * @var array<string, array<string, class-string>> declaration => foreign name => crucible's class
     */
    public const array DECLARATIONS = [
        'phpunit' => [
            'PHPUnit\Framework\Assert'                       => Assert::class,
            'PHPUnit\Framework\AssertionFailedError'         => AssertionFailedError::class,
            'PHPUnit\Framework\Constraint\Constraint'        => Constraint::class,
            'PHPUnit\Framework\Constraint\LogicalNot'        => LogicalNot::class,
            'PHPUnit\Framework\Exception'                    => Exception::class,
            'PHPUnit\Framework\ExpectationFailedException'   => ExpectationFailedException::class,
            'PHPUnit\Framework\TestCase'                     => \Crucible2\Runner\TestCase::class,
            'SebastianBergmann\Comparator\ComparisonFailure' => ComparisonFailure::class,
            'SebastianBergmann\Exporter\Exporter'            => Exporter::class,
        ],
        'mockery' => [
            'Mockery'               => \Crucible2\Runner\Double\Mockery::class,
            'Mockery\MockInterface' => \Crucible2\Runner\Double\MockInterface::class,
        ],
    ];

    /** @var list<string> */
    private static array $declared = [];

    /** @param list<string> $declared the declarations the run makes */
    public static function install(array $declared): void
    {
        $unknown = array_diff($declared, array_keys(self::DECLARATIONS));
        if ($unknown !== []) {
            throw new LogicException('no foreign names are declared as ' . implode(', ', $unknown) . '; crucible knows ' . implode(', ', array_keys(self::DECLARATIONS)));
        }

        $taken = [];
        foreach ($declared as $declaration) {
            foreach (array_keys(self::DECLARATIONS[$declaration]) as $name) {
                if (class_exists($name, false) || interface_exists($name, false)) {
                    $taken[] = $name;
                }
            }
        }
        if ($taken !== []) {
            throw new LogicException(implode(', ', $taken) . ' already declared before the bootstrap; crucible answers none of the ' . implode(', ', $declared) . ' names');
        }

        foreach ($declared as $declaration) {
            foreach (self::DECLARATIONS[$declaration] as $name => $class) {
                class_alias($class, $name);
            }
        }
        self::$declared = $declared;
    }

    /**
     * What to add to an error that missed an undeclared name: which
     * declaration answers it. Empty for any other error.
     */
    public static function hint(Throwable $e): string
    {
        if (preg_match('/^(?:Class|Interface) "([^"]+)" not found$/', $e->getMessage(), $match) !== 1) {
            return '';
        }
        foreach (self::DECLARATIONS as $declaration => $names) {
            if (isset($names[$match[1]]) && !in_array($declaration, self::$declared, true)) {
                return "; crucible answers it when the run declares the {$declaration} names";
            }
        }
        if (isset(\Crucible2\Runner\Browser\Names::NAMES[$match[1]]) && \Crucible2\Runner\Browser\Browsing::$handler === null) {
            return '; crucible answers it when the root crucible.toml declares a browser, [php.browser] requestHandler = ...';
        }

        return '';
    }
}
