from django.db import models, transaction


class Product(models.Model):
    name = models.TextField()
    stock = models.PositiveIntegerField()


def order(product: int, n: int) -> int:
    with transaction.atomic():
        p = Product.objects.select_for_update().get(pk=product)
        p.stock -= n
        p.save()
        return p.stock
