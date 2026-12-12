# The declared names, under the real packages

Run against an installed Laravel and Hallmark, never a copy of them: `crates/php/tests/oracle.rs`
loads them from the project `CRUCIBLE_ORACLE` names, and is skipped by name without one. Each
test calls the package's own code, which reaches the PHPUnit names crucible answers.

```php
declare(strict_types=1);

use Hallmark\Level;
use Hallmark\PHPUnit\LogRecordConstraint;
use Illuminate\Http\Response;
use Illuminate\Testing\Assert;
use Illuminate\Testing\Constraints\SeeInOrder;
use Illuminate\Testing\TestResponse;
use PHPUnit\Framework\Constraint\LogicalNot;

it('holds Laravel\'s array subset', function (): void {
    Assert::assertArraySubset(['a' => 1], ['a' => 1, 'b' => 2]);
});

it('fails Laravel\'s array subset with its comparison', function (): void {
    Assert::assertArraySubset(['a' => 2], ['a' => 1]);
});

it('holds Laravel\'s constraint', function (): void {
    Assert::assertThat(['a', 'c'], new SeeInOrder('a b c'));
});

it('fails Laravel\'s constraint with its description', function (): void {
    Assert::assertThat(['c', 'a'], new SeeInOrder('a b c'));
});

it('turns Laravel\'s constraint around', function (): void {
    Assert::assertThat(['c', 'a'], new LogicalNot(new SeeInOrder('a b c')));
});

it('fails a response through Laravel\'s rewritten message', function (): void {
    TestResponse::fromBaseResponse(new Response('gone', 404))->assertStatus(200);
});

it('fails Hallmark\'s constraint with what it adds', function (): void {
    Assert::assertThat([], new LogRecordConstraint(Level::Error));
});
```
