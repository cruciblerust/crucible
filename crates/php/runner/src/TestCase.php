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
    private ?Double\Factory $doubles = null;

    final public function __construct(private readonly string $name) {}

    private function doubles(): Double\Factory
    {
        return $this->doubles ??= new Double\Factory();
    }

    /** @param class-string $originalClassName */
    final protected function createMock(string $originalClassName): object
    {
        return $this->doubles()->create($originalClassName);
    }

    /** @param class-string $originalClassName */
    final protected function createStub(string $originalClassName): object
    {
        return $this->doubles()->create($originalClassName, null, true);
    }

    /** @param class-string $originalClassName */
    final protected function createPartialMock(string $originalClassName, array $methods): object
    {
        return $this->doubles()->create($originalClassName, array_values($methods));
    }

    /** @param class-string $originalClassName @param array<string, mixed> $configuration */
    final protected function createConfiguredMock(string $originalClassName, array $configuration): object
    {
        $mock = $this->createMock($originalClassName);
        foreach ($configuration as $method => $value) {
            $mock->method((string) $method)->willReturn($value);
        }

        return $mock;
    }

    /** @param class-string $originalClassName @param array<string, mixed> $configuration */
    final protected function createConfiguredStub(string $originalClassName, array $configuration): object
    {
        $stub = $this->createStub($originalClassName);
        foreach ($configuration as $method => $value) {
            $stub->method((string) $method)->willReturn($value);
        }

        return $stub;
    }

    /** @param class-string $className */
    final protected function getMockBuilder(string $className): Double\MockBuilder
    {
        return new Double\MockBuilder($this->doubles(), $className);
    }

    /** @param class-string $className */
    final protected function getStubBuilder(string $className): Double\MockBuilder
    {
        return $this->getMockBuilder($className);
    }

    /** @param list<class-string> $interfaces */
    final protected function createMockForIntersectionOfInterfaces(array $interfaces): object
    {
        return $this->doubles()->create($interfaces);
    }

    /** @param list<class-string> $interfaces */
    final protected function createStubForIntersectionOfInterfaces(array $interfaces): object
    {
        return $this->doubles()->create($interfaces, null, true);
    }

    final protected function any(): Double\InvocationCount
    {
        return Double\InvocationCount::any();
    }

    final protected function never(): Double\InvocationCount
    {
        return Double\InvocationCount::never();
    }

    final protected function once(): Double\InvocationCount
    {
        return Double\InvocationCount::once();
    }

    final protected function exactly(int $count): Double\InvocationCount
    {
        return Double\InvocationCount::exactly($count);
    }

    final protected function atLeastOnce(): Double\InvocationCount
    {
        return Double\InvocationCount::atLeastOnce();
    }

    final protected function atLeast(int $count): Double\InvocationCount
    {
        return Double\InvocationCount::atLeast($count);
    }

    final protected function atMost(int $count): Double\InvocationCount
    {
        return Double\InvocationCount::atMost($count);
    }

    /** Called by the runner after tearDown; unmet expectations fail the test. */
    final public function verifyTestDoubles(): void
    {
        $count = $this->doubles?->expectationCount() ?? 0;
        $this->doubles?->verify();
        $this->doubles = null;
        Double\Mockery::close();
        if ($count > 0) {
            Assertions::$count += $count;
        }
    }

    /** The test's name, as its id writes it after the file. */
    final public function name(): string
    {
        return $this->name;
    }

    /** Read a frontmatter value from the test's merged context. */
    final public function meta(?string $key = null, mixed $default = null): mixed
    {
        return Context::get($key, $default);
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
