<?php

declare(strict_types=1);

namespace Crucible2\Runner;

/**
 * What `$this` is inside a test and its hooks: a fresh object per test,
 * named as the test's id names it, extended by the traits uses() names.
 *
 * It carries the assertions as methods, so a trait written against them, as
 * Laravel's testing concerns are (`$this->assertThat()`), works on it. It is
 * also the class a run that declares the `phpunit` names answers
 * `PHPUnit\Framework\TestCase` with (PhpUnit\Names), so code typed against
 * that name, as Laravel's lifecycle is, takes it.
 *
 * The runner runs `setUpBeforeClass()` before a file's first test on the
 * class and `tearDownAfterClass()` after its last; `setUp()` and
 * `tearDown()` around each test, the hooks between them.
 */
class TestCase extends PhpUnit\Assert
{
    final public function __construct(private readonly string $name) {}

    /** The test's name, as its id writes it after the file. */
    final public function name(): string
    {
        return $this->name;
    }

    /** Assertions made some other way, counted as the test's. */
    final public function addToAssertionCount(int $count): void
    {
        Assertions::$count += $count;
    }

    public static function setUpBeforeClass(): void {}

    public static function tearDownAfterClass(): void {}

    protected function setUp(): void {}

    protected function tearDown(): void {}
}
