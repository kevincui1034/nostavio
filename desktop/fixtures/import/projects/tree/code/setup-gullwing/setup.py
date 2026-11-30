from setuptools import setup

setup(
    name="gullwing",
    install_requires=[
        "flask>=3.0",
        'celery[redis]>=5.4; python_version >= "3.10"',
    ],
    extras_require={
        "ml": ["xgboost>=2.1"],
    },
)
